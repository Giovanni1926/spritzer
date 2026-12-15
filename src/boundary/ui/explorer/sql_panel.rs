//! Barra SQL e pannello «Risultati» dei file `.sql` dentro l'editor.
//!
//! ```text
//! ┌ query.sql ─────────────────────────────── Salva ✕ ┐  intestazione dell'editor
//! │ ● prod ▾   ▶ Esegui   ▶ Tutto   ■ Annulla   stato │  barra SQL
//! │ SELECT …                                          │  testo
//! ├─ Risultati 1 │ Risultati 2 │ Messaggi ────────────┤  divisore trascinabile e schede
//! │   # │ id   │ nome      │ importo │                │  griglia virtualizzata
//! │ 1000 righe · 0,42 s · 3 celle                     │  stato dei risultati
//! └───────────────────────────────────────────────────┘
//! ```
//!
//! La griglia disegna solo le righe e le colonne visibili (altezza di riga fissa: posizione e
//! hit-test in O(1)); il modello dei risultati e la copia TSV sono in src/entity/sql.rs,
//! l'esecuzione in src/boundary/system/sql.rs.

use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::boundary::system::sql::{self as runner, Ev};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{ColClass, ResultSet, SqlConfig, cell_display, elapsed_label, to_tsv};
use crate::entity::theme::Theme;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Altezza della barra SQL sotto l'intestazione dell'editor.
pub const BAR_H: f32 = 30.0;
/// Schede del pannello risultati.
const TABS_H: f32 = 26.0;
/// Intestazione della griglia: nome e tipo.
const HEAD_H: f32 = 36.0;
const ROW_H: f32 = 22.0;
const STATUS_H: f32 = 22.0;
/// Barra di scorrimento (zona sensibile).
const BAR: f32 = 10.0;
/// Altezza minima di testo e risultati.
const MIN_H: f32 = 80.0;
/// Righe usate per stimare le larghezze delle colonne.
const SAMPLE: usize = 200;
/// Id del menu delle connessioni: `CONN_ID` + indice in `[[sql.connections]]`.
const CONN_ID: u32 = 1;
const CLOSE_ID: u32 = 9000;

/// Pulsanti della barra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarBtn {
    Connection,
    Run,
    RunAll,
    Cancel,
}

/// Esito di un evento del pannello per l'explorer.
#[derive(Clone, Debug)]
pub enum Out {
    None,
    /// Eseguire: istruzione sotto il cursore o selezione (`all` = tutto il file).
    Run { all: bool },
    /// Menu delle connessioni da aprire con l'angolo in (x, y).
    Menu(Menu, f32, f32),
    /// Inizia un trascinamento (divisore o selezione): catturare il mouse.
    Capture,
}

/// Un risultato tabellare con la sua vista.
struct Tab {
    /// Indice dell'istruzione che l'ha prodotto.
    stmt: usize,
    rs: ResultSet,
    elapsed_ms: u128,
    done: bool,
    /// Larghezze delle colonne (DIP) e righe già misurate.
    widths: Vec<f32>,
    measured: usize,
    scroll_x: f32,
    scroll_y: f32,
    sel: Option<Sel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelKind {
    Cells,
    /// Righe intere (click sul numero di riga).
    Rows,
    /// Colonne intere (click sull'intestazione).
    Cols,
}

/// Selezione rettangolare: cella di partenza e cella corrente (riga, colonna).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

struct Msg {
    text: String,
    error: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    /// Divisore fra testo e risultati: y del click e altezza in quel momento.
    Divider { y0: f32, h0: f32 },
    /// Selezione col mouse nella griglia.
    Select,
}

/// Geometria dell'ultimo disegno (per mouse e tastiera).
#[derive(Clone, Copy, Debug)]
struct Geo {
    bar: Rect,
    results: Rect,
    tabs: Rect,
    grid: Rect,
    /// Larghezza della colonna dei numeri di riga.
    num_w: f32,
}

pub struct SqlPanel {
    path: PathBuf,
    /// Connessione scelta (nome in `[[sql.connections]]`).
    pub conn: Option<String>,
    /// Lavoro in corso e quando è partito.
    job: Option<u64>,
    started: Option<Instant>,
    /// Testo delle istruzioni del lavoro (per i messaggi).
    stmts: Vec<String>,
    tabs: Vec<Tab>,
    msgs: Vec<Msg>,
    msg_scroll: f32,
    /// Scheda mostrata: indice in `tabs`, `tabs.len()` = Messaggi.
    tab: usize,
    /// Altezza del pannello risultati (DIP); 0 = ancora mai mostrato.
    height: f32,
    /// La tastiera va alla griglia (frecce, Ctrl+C) invece che al testo.
    pub grid_focus: bool,
    drag: Drag,
    geo: Geo,
}

impl Default for Geo {
    fn default() -> Self {
        let z = Rect::new(0.0, 0.0, 0.0, 0.0);
        Self { bar: z, results: z, tabs: z, grid: z, num_w: 0.0 }
    }
}

/// Dimensione di un carattere medio e di una cifra nel font dell'interfaccia.
fn char_w(d: &Draw) -> f32 {
    (d.r.ui_text_width("0000000000") / 10.0).max(4.0)
}

impl SqlPanel {
    pub fn new(path: &Path) -> SqlPanel {
        SqlPanel {
            path: path.to_path_buf(),
            conn: runner::remembered(path),
            job: None,
            started: None,
            stmts: Vec::new(),
            tabs: Vec::new(),
            msgs: Vec::new(),
            msg_scroll: 0.0,
            tab: 0,
            height: 0.0,
            grid_focus: false,
            drag: Drag::None,
            geo: Geo::default(),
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

    // ---------- esecuzione ----------

    /// Un lavoro è partito con queste istruzioni: si svuotano i risultati precedenti.
    pub fn start(&mut self, job: u64, stmts: Vec<String>, conn: &str) {
        self.job = Some(job);
        self.started = Some(Instant::now());
        self.tabs.clear();
        self.msgs.clear();
        self.msg_scroll = 0.0;
        self.tab = 0;
        let n = stmts.len();
        self.stmts = stmts;
        let text = if n == 1 { fill("Esecuzione su «{}»…", &[conn]) } else { fill("Esecuzione di {} istruzioni su «{}»…", &[&n.to_string(), conn]) };
        self.msgs.push(Msg { text, error: false });
    }

    /// Errore prima dell'esecuzione (connessione, password): solo un messaggio.
    pub fn fail(&mut self, text: &str) {
        self.tabs.clear();
        self.msgs.clear();
        self.msgs.push(Msg { text: text.to_string(), error: true });
        self.tab = 0;
    }

    /// Ferma il lavoro in corso (fra un blocco di righe e l'altro).
    pub fn cancel(&mut self) {
        if let Some(job) = self.job {
            runner::cancel(job);
        }
    }

    fn stmt_label(&self, i: usize) -> String {
        let s: String = self.stmts.get(i).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let short = cell_display(&s, 60);
        fill("Istruzione {}: {}", &[&(i + 1).to_string(), &short])
    }

    /// Prende i risultati arrivati (`Wake::Sql`). True se è cambiato qualcosa.
    pub fn poll(&mut self) -> bool {
        let Some(job) = self.job else { return false };
        let evs = runner::take(job);
        if evs.is_empty() {
            return false;
        }
        let comma = crate::entity::i18n::lang() == crate::entity::i18n::Lang::It;
        for ev in evs {
            match ev {
                Ev::Connected(dbms) => {
                    let text = if dbms.is_empty() { tr("Connesso").to_string() } else { fill("Connesso a {}", &[&dbms]) };
                    self.msgs.push(Msg { text, error: false });
                }
                Ev::Columns { stmt, columns } => self.tabs.push(Tab {
                    stmt,
                    rs: ResultSet { columns, rows: Vec::new(), truncated: false },
                    elapsed_ms: 0,
                    done: false,
                    widths: Vec::new(),
                    measured: 0,
                    scroll_x: 0.0,
                    scroll_y: 0.0,
                    sel: None,
                }),
                Ev::Rows { stmt, rows } => {
                    if let Some(t) = self.tabs.iter_mut().rev().find(|t| t.stmt == stmt) {
                        t.rs.rows.extend(rows);
                    }
                }
                Ev::Done { stmt, rows, affected, truncated, elapsed_ms } => {
                    let time = elapsed_label(elapsed_ms, comma);
                    let what = match (rows, affected) {
                        (Some(n), _) if truncated => fill("{} righe lette (limite raggiunto, altre non lette)", &[&n.to_string()]),
                        (Some(1), _) => tr("1 riga").to_string(),
                        (Some(n), _) => fill("{} righe", &[&n.to_string()]),
                        (None, Some(1)) => tr("1 riga toccata").to_string(),
                        (None, Some(n)) => fill("{} righe toccate", &[&n.to_string()]),
                        (None, None) => tr("eseguita").to_string(),
                    };
                    if let Some(t) = self.tabs.iter_mut().rev().find(|t| t.stmt == stmt) {
                        t.rs.truncated = truncated;
                        t.elapsed_ms = elapsed_ms;
                        t.done = true;
                    }
                    let text = format!("{} — {what} · {time}", self.stmt_label(stmt));
                    self.msgs.push(Msg { text, error: false });
                }
                Ev::Error { stmt, message } => {
                    let head = if self.stmts.is_empty() { String::new() } else { format!("{}\n", self.stmt_label(stmt)) };
                    self.msgs.push(Msg { text: format!("{head}{message}"), error: true });
                }
                Ev::Finished { cancelled } => {
                    self.job = None;
                    if cancelled {
                        self.msgs.push(Msg { text: tr("Interrotta: le istruzioni rimanenti non sono state eseguite.").into(), error: true });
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

    // ---------- menu delle connessioni ----------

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
                    MenuItem::new(CONN_ID + i as u32, &label).shortcut(&c.summary())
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

    /// Voce scelta nel menu delle connessioni.
    pub fn menu_chosen(&mut self, id: u32, cfg: &SqlConfig) {
        if id == CLOSE_ID {
            if let Some(name) = &self.conn {
                runner::close(name);
                self.msgs.push(Msg { text: fill("Connessione «{}» chiusa.", &[name]), error: false });
            }
            return;
        }
        let Some(c) = id.checked_sub(CONN_ID).and_then(|i| cfg.connections.get(i as usize)) else { return };
        let name = c.name.trim().to_string();
        runner::remember(&self.path, &name);
        self.conn = Some(name);
    }

    // ---------- geometria ----------

    fn bar_buttons(&self, bar: Rect, d: Option<&Draw>, label: &str) -> Vec<(BarBtn, Rect, String)> {
        let y = bar.y + 4.0;
        let h = bar.h - 8.0;
        let conn_label = format!("● {label}  ▾");
        let w = d.map_or(conn_label.chars().count() as f32 * 7.5, |d| d.r.ui_text_width(&conn_label)) + 20.0;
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

    fn tab_rects(&self, d: Option<&Draw>) -> Vec<(usize, Rect, String)> {
        let r = self.geo.tabs;
        let mut x = r.x + 6.0;
        let mut out = Vec::new();
        let many = self.tabs.len() > 1;
        for i in 0..=self.tabs.len() {
            let label = if i == self.tabs.len() {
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
        self.tabs.get(self.tab)
    }

    /// Cella (riga, colonna) sotto il punto; `None` per la riga = intestazione, per la colonna =
    /// numero di riga. Fuori dalla griglia: `None`.
    fn cell_at(&self, x: f32, y: f32) -> Option<(Option<usize>, Option<usize>)> {
        let g = self.geo.grid;
        let t = self.current()?;
        if !g.contains(x, y) {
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
        let n = t.rs.rows.len();
        Some((row.map(|r| r.min(n.saturating_sub(1))), col))
    }

    // ---------- mouse ----------

    /// Click sinistro sulla barra o sui risultati.
    pub fn mouse_down(&mut self, x: f32, y: f32, shift: bool, cfg: &SqlConfig) -> Out {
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
            };
        }
        if self.over_divider(x, y) {
            self.drag = Drag::Divider { y0: y, h0: self.geo.results.h };
            return Out::Capture;
        }
        if !self.geo.results.contains(x, y) {
            return Out::None;
        }
        if let Some((i, _, _)) = self.tab_rects(None).into_iter().find(|(_, r, _)| r.contains(x, y)) {
            self.tab = i;
            return Out::None;
        }
        self.grid_focus = true;
        let Some((row, col)) = self.cell_at(x, y) else { return Out::None };
        let tab = self.tab;
        let Some(t) = self.tabs.get_mut(tab) else { return Out::None };
        if t.rs.rows.is_empty() && row.is_some() {
            return Out::None;
        }
        let (kind, cell) = match (row, col) {
            (None, Some(c)) => (SelKind::Cols, (0, c)),
            (Some(r), None) => (SelKind::Rows, (r, 0)),
            (Some(r), Some(c)) => (SelKind::Cells, (r, c)),
            (None, None) => {
                // Angolo in alto a sinistra: tutto.
                t.sel = Some(Sel { kind: SelKind::Rows, anchor: (0, 0), cur: (t.rs.rows.len().saturating_sub(1), 0) });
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

    /// Mouse trascinato dopo [`SqlPanel::mouse_down`]; `avail` = altezza di testo + risultati.
    pub fn mouse_drag(&mut self, x: f32, y: f32, avail: f32) {
        match self.drag {
            Drag::Divider { y0, h0 } => {
                self.height = (h0 - (y - y0)).clamp(MIN_H, (avail - MIN_H).max(MIN_H));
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
            Drag::None => {}
        }
    }

    pub fn mouse_up(&mut self) {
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
        let tab = self.tab;
        match self.tabs.get_mut(tab) {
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
            return 10 + i as u32;
        }
        if self.over_divider(x, y) {
            return 9;
        }
        0
    }

    /// Testo del tooltip del pulsante sotto il punto.
    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, &'static str)> {
        let (b, r) = self.bar_button_at(x, y)?;
        let text = match b {
            BarBtn::Connection => "Connessione del file (ricordata per file)",
            BarBtn::Run => "Esegui l'istruzione sotto il cursore o la selezione (Ctrl+Invio)",
            BarBtn::RunAll => "Esegui tutto il file (Ctrl+Shift+Invio)",
            BarBtn::Cancel => "Ferma la lettura dei risultati e le istruzioni rimanenti",
        };
        Some((r, text))
    }

    // ---------- tastiera della griglia ----------

    fn page_rows(&self) -> usize {
        (((self.geo.grid.h - HEAD_H) / ROW_H).floor() as usize).saturating_sub(1).max(1)
    }

    /// Tasto con la griglia attiva. True se gestito.
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool) -> bool {
        if vk == 0x1B {
            self.grid_focus = false;
            return true;
        }
        if ctrl && vk == 0x43 {
            self.copy(shift);
            return true;
        }
        let page = self.page_rows();
        let tab = self.tab;
        let Some(t) = self.tabs.get_mut(tab) else { return false };
        let (n, m) = (t.rs.rows.len(), t.rs.columns.len());
        if n == 0 || m == 0 {
            return true;
        }
        if ctrl && vk == 0x41 {
            t.sel = Some(Sel { kind: SelKind::Rows, anchor: (0, 0), cur: (n - 1, 0) });
            return true;
        }
        let s = t.sel.unwrap_or(Sel { kind: SelKind::Cells, anchor: (0, 0), cur: (0, 0) });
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
            _ => return false,
        };
        t.sel = Some(if shift && s.kind == SelKind::Cells { Sel { cur: to, ..s } } else { Sel { kind: SelKind::Cells, anchor: to, cur: to } });
        self.ensure_visible();
        true
    }

    /// Copia la selezione (o, senza selezione, il risultato intero) in TSV; nei Messaggi il
    /// loro testo. L'intestazione con `header` o se sono selezionate colonne intere.
    pub fn copy(&self, header: bool) {
        let Some(t) = self.current() else {
            let text: Vec<&str> = self.msgs.iter().map(|m| m.text.as_str()).collect();
            clipboard::set_text(&text.join("\r\n"));
            return;
        };
        let (n, m) = (t.rs.rows.len(), t.rs.columns.len());
        let (rows, cols, head) = match t.sel {
            Some(s) => {
                let (rr, cc) = s.ranges(n, m);
                (rr, cc, header || s.kind == SelKind::Cols)
            }
            None => (0..n, 0..m, true),
        };
        clipboard::set_text(&to_tsv(&t.rs, rows, cols, head));
    }

    fn clamp_scroll(&mut self) {
        let g = self.geo.grid;
        let num_w = self.geo.num_w;
        if let Some(t) = self.tabs.get_mut(self.tab) {
            let content_h = t.rs.rows.len() as f32 * ROW_H;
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
                BarBtn::Connection => true,
            };
            if hovered(&r) && enabled {
                d.fill(r.x, r.y, r.w, r.h, hex(t.surface));
            }
            d.outline(r.x, r.y, r.w, r.h, hex(t.surface), 1.0);
            let fg = if !enabled {
                hex(t.muted).with_alpha(0.5)
            } else if matches!(b, BarBtn::Run | BarBtn::RunAll) {
                hex(t.ok)
            } else {
                hex(t.fg)
            };
            if b == BarBtn::Connection {
                // Pallino nel colore della connessione, poi il nome (dato dell'utente: non tradotto).
                d.ui_text("●", r.x + 10.0, r.y + (r.h - 17.0) / 2.0, 14.0, r.h, hex(dot));
                let rest = text.trim_start_matches('●').trim_start();
                d.text(rest, r.x + 24.0, r.y + (r.h - 17.0) / 2.0, r.w - 28.0, r.h, fg, Font::Ui);
            } else {
                let lw = d.r.ui_text_width(&text);
                d.ui_text(&text, r.x + (r.w - lw) / 2.0, r.y + (r.h - 17.0) / 2.0, r.w, r.h, fg);
            }
            right = r.x + r.w;
        }
        // Stato a destra: in esecuzione, sola lettura.
        let mut status = String::new();
        if self.running() {
            status = tr("in esecuzione…").into();
        } else if conn.is_some_and(|c| c.read_only) {
            status = tr("sola lettura").into();
        }
        if !status.is_empty() {
            let w = d.r.ui_text_width(&status);
            let x = (bar.x + bar.w - w - 12.0).max(right + 10.0);
            d.ui_text(&status, x, bar.y + 6.0, bar.x + bar.w - x, 18.0, hex(if self.running() { t.warn } else { t.muted }));
        }
    }

    /// Disegna il pannello risultati in `r` (vuoto se 0 di altezza).
    pub fn draw_results(&mut self, d: &mut Draw, r: Rect, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        self.geo.results = r;
        if r.h <= 0.0 {
            self.geo.tabs = Rect::new(r.x, r.y, 0.0, 0.0);
            self.geo.grid = self.geo.tabs;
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
        for (i, rr, label) in self.tab_rects(Some(d)) {
            let active = i == self.tab;
            if active {
                d.fill(rr.x, rr.y, rr.w, rr.h, hex(t.bg));
                d.fill(rr.x, rr.y + rr.h - 2.0, rr.w, 2.0, hex(if focused && self.grid_focus { t.accent } else { t.surface }));
            } else if hover.is_some_and(|(x, y)| rr.contains(x, y)) {
                d.fill(rr.x, rr.y, rr.w, rr.h, hex(t.surface).with_alpha(0.5));
            }
            let err = i == self.tabs.len() && self.msgs.iter().any(|m| m.error);
            let color = if err { t.err } else if active { t.fg } else { t.muted };
            d.text(&label, rr.x + 10.0, rr.y + (rr.h - 17.0) / 2.0, rr.w - 12.0, rr.h, hex(color), Font::Ui);
        }
        let body = Rect::new(r.x, tabs.y + tabs.h, r.w, (r.h - TABS_H - 1.0 - STATUS_H).max(0.0));
        let status = Rect::new(r.x, r.y + r.h - STATUS_H, r.w, STATUS_H);
        self.geo.grid = body;
        if self.tab < self.tabs.len() {
            self.draw_grid(d, body, t, focused);
        } else {
            self.geo.num_w = 0.0;
            self.draw_messages(d, body, t);
        }
        self.draw_status(d, status, t);
        d.pop_clip();
    }

    fn draw_messages(&mut self, d: &mut Draw, r: Rect, t: &Theme) {
        let lh = 19.0;
        let mut y = r.y + 6.0 - self.msg_scroll;
        let lines: usize = self.msgs.iter().map(|m| m.text.lines().count().max(1)).sum();
        self.msg_scroll = self.msg_scroll.clamp(0.0, (lines as f32 * lh + 12.0 - r.h).max(0.0));
        d.push_clip(r.x, r.y, r.w, r.h);
        for m in &self.msgs {
            for line in m.text.lines() {
                if y + lh >= r.y && y <= r.y + r.h {
                    d.text(line, r.x + 12.0, y, r.w - 24.0, lh, hex(if m.error { t.err } else { t.fg }), Font::Ui);
                }
                y += lh;
            }
        }
        d.pop_clip();
    }

    fn draw_status(&self, d: &mut Draw, s: Rect, t: &Theme) {
        d.fill(s.x, s.y, s.w, s.h, hex(t.mantle));
        d.fill(s.x, s.y, s.w, 1.0, hex(t.surface));
        let comma = crate::entity::i18n::lang() == crate::entity::i18n::Lang::It;
        let text = match self.current() {
            Some(tab) => {
                let n = tab.rs.rows.len();
                let mut parts = vec![if n == 1 { tr("1 riga").to_string() } else { fill("{} righe", &[&n.to_string()]) }];
                if tab.rs.truncated {
                    parts.push(tr("limite raggiunto: altre righe non lette").into());
                }
                if tab.done {
                    parts.push(elapsed_label(tab.elapsed_ms, comma));
                } else {
                    parts.push(tr("lettura…").into());
                }
                if let Some(sel) = tab.sel {
                    let (rr, cc) = sel.ranges(n, tab.rs.columns.len());
                    let k = rr.len() * cc.len();
                    parts.push(if k == 1 { tr("1 cella").to_string() } else { fill("{} celle", &[&k.to_string()]) });
                }
                parts.join("  ·  ")
            }
            None => {
                let errors = self.msgs.iter().filter(|m| m.error).count();
                if errors > 0 { fill("{} errori", &[&errors.to_string()]) } else { String::new() }
            }
        };
        d.text(&text, s.x + 12.0, s.y + 3.0, s.w * 0.75, s.h, hex(t.muted), Font::Ui);
        let hint = if self.current().is_some() { "Ctrl+C copia (TSV)" } else { "" };
        if !hint.is_empty() {
            let w = d.r.ui_text_width(hint);
            d.ui_text(hint, s.x + s.w - w - 12.0, s.y + 3.0, w + 4.0, s.h, hex(t.muted));
        }
    }

    /// Griglia virtualizzata del risultato corrente in `g`.
    fn draw_grid(&mut self, d: &mut Draw, g: Rect, t: &Theme, focused: bool) {
        let cw = char_w(d);
        let tab = self.tab;
        let Some(tb) = self.tabs.get_mut(tab) else { return };
        measure(tb, cw);
        let n = tb.rs.rows.len();
        let num_w = (n.max(1).to_string().len().max(2) as f32 * cw + 18.0).round();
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
            let row = &tb.rs.rows[r];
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

        // Intestazione fissa: nome e tipo.
        d.fill(g.x, g.y, g.w, HEAD_H, hex(t.mantle));
        d.push_clip(data_x, g.y, (g.w - num_w).max(0.0), HEAD_H);
        for &k in &visible {
            let (cx, w) = (xs[k], tb.widths[k]);
            let c = &tb.rs.columns[k];
            if sel_cols.contains(&k) && tb.sel.is_some_and(|s| s.kind == SelKind::Cols) {
                d.fill(cx, g.y, w, HEAD_H, sel_color);
            }
            let max_chars = ((w - 12.0) / cw).floor().max(1.0) as usize;
            d.text(&cell_display(&c.name, max_chars), cx + 6.0, g.y + 2.0, w - 10.0, 18.0, hex(t.fg), Font::Ui);
            d.text(&cell_display(&c.type_name, max_chars), cx + 6.0, g.y + 18.0, w - 10.0, 16.0, hex(t.muted), Font::Ui);
            d.fill(cx + w - 1.0, g.y + 4.0, 1.0, HEAD_H - 8.0, hex(t.surface));
        }
        d.pop_clip();
        d.fill(g.x, g.y + HEAD_H - 1.0, g.w, 1.0, hex(t.surface));

        // Numeri di riga, fissi a sinistra.
        d.fill(g.x, rows_y, num_w, view_h, hex(t.mantle));
        d.push_clip(g.x, rows_y, num_w, view_h);
        for r in first..last {
            let y = rows_y + r as f32 * ROW_H - tb.scroll_y;
            if sel_rows.contains(&r) && tb.sel.is_some() {
                d.fill(g.x, y, num_w, ROW_H, sel_color);
            }
            let s = (r + 1).to_string();
            let tw = s.len() as f32 * cw;
            d.text(&s, g.x + num_w - 8.0 - tw, y + 2.0, tw + 6.0, ROW_H, hex(t.muted), Font::Ui);
        }
        d.pop_clip();
        d.fill(g.x + num_w - 1.0, g.y, 1.0, g.h, hex(t.surface));
        if tb.rs.columns.is_empty() {
            d.ui_text("Nessuna colonna", data_x + 12.0, rows_y + 8.0, 300.0, 18.0, hex(t.muted));
        } else if n == 0 && tb.done {
            d.ui_text("Nessuna riga", data_x + 12.0, rows_y + 8.0, 300.0, 18.0, hex(t.muted));
        }

        // Barre di scorrimento sottili (solo indicatori).
        let content_h = n as f32 * ROW_H;
        if content_h > view_h && view_h > 0.0 {
            let h = (view_h * view_h / content_h).max(24.0);
            let max = (content_h - view_h).max(1.0);
            let y = rows_y + (view_h - h) * (tb.scroll_y / max).min(1.0);
            d.fill(g.x + g.w - 6.0, y, 4.0, h, hex(t.muted).with_alpha(0.35));
        }
        let content_w: f32 = tb.widths.iter().sum();
        let view_w = (g.w - num_w).max(0.0);
        if content_w > view_w && view_w > 0.0 {
            let w = (view_w * view_w / content_w).max(24.0);
            let max = (content_w - view_w).max(1.0);
            let x = data_x + (view_w - w) * (tb.scroll_x / max).min(1.0);
            d.fill(x, g.y + g.h - 6.0, w, 4.0, hex(t.muted).with_alpha(0.35));
        }
    }
}

/// Larghezze delle colonne da intestazione, tipo e un campione delle prime righe (caratteri ×
/// larghezza media), fra un minimo e un massimo. Si rimisura finché arrivano righe del campione.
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
fn parse_color(s: &str) -> Option<u32> {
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
        Tab {
            stmt: 0,
            rs: ResultSet {
                columns: vec![Column { name: "id".into(), type_name: "int".into(), class: ColClass::Int }, Column { name: "descrizione".into(), type_name: "nvarchar(200)".into(), class: ColClass::Text }],
                rows: (0..n).map(|i| vec![Some(i.to_string().into()), if i % 2 == 0 { None } else { Some("x".repeat(i).into()) }].into_boxed_slice()).collect(),
                truncated: false,
            },
            elapsed_ms: 0,
            done: true,
            widths: Vec::new(),
            measured: 0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            sel: None,
        }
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
}
