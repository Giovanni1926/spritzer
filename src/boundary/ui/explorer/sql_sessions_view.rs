//! Analisi delle sessioni SQL (Session Browser in stile Toad) nella colonna a destra dei file
//! `.sql`, in alternativa esclusiva all'explorer delle risorse ([`super::sql_schema::SchemaView`]).
//!
//! Disegnata interamente in Direct2D nel tema corrente, senza controlli Win32 figli:
//! - bordo sinistro trascinabile con larghezza propria indipendente dall'esplora risorse;
//! - intestazione `SESSIONI · <CONN>` con contatore attive, selettore di auto-refresh, pulsante per
//!   invertire il layout (affiancato / impilato), `⟳` e `✕`;
//! - barra strumenti con filtro rapido in linea, toggle `Attive`, menu `Raggruppa`, toggle
//!   `Dettagli`, toggle `RAC (GV$)` per Oracle e pulsanti `Interrompi` / `Termina` con conferma;
//! - quadro principale con le 4 schede d'istanza (`Sessioni`, `Lock`, `RBS / Undo`, `Attese`) e
//!   albero raggruppabile con evidenziazione delle sessioni attive e bloccate;
//! - divisore interno trascinabile e quadro dettagli con tutte le 11 schede di Toad (`Sessione`,
//!   `Processo`, `I/O`, `Attese`, `Istruzione corrente` con SQL evidenziato + albero
//!   `Piano di esecuzione` + `Informazioni`, `Cursori aperti`, `Accessi`, `Lock`, `RBS / Undo`,
//!   `Operazioni lunghe` con barra di avanzamento, `Statistiche` con filtro rapido).
//!
//! Qui stanno stato, geometria, mouse e tastiera; il disegno con lo stile condiviso dei pannelli
//! interni è in `sql_sessions_draw.rs`, i menu in `sql_sessions_menu.rs`.

use super::MIN_EDITOR_W;
use super::sql_schema::{monitor_connect_string, monitor_quiet};
use crate::boundary::platform::clipboard;
use crate::boundary::platform::window::{PromptColors, Window};
use crate::boundary::system::sql::sessions as mon;
use crate::boundary::ui::es;
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{Engine, SqlConfig, SqlConnection};
use crate::entity::sql_sessions::{
    DetailPayload, DetailTab, GridData, GroupBy, KillKind, MainTab, SessionKey, SessionRow, StmtSubTab, TreeRow,
    build_tree, editor_explain_snippet, kill_sql, supports_sessions, visible_plan_nodes,
};
use crate::entity::text::syntax::{self, Lang, State};
use crate::entity::theme::Theme;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

#[path = "sql_sessions_draw.rs"]
mod draw;
#[path = "sql_sessions_menu.rs"]
mod menu;

const DEFAULT_W: f32 = 640.0;
const MIN_W: f32 = 340.0;
const HEADER_H: f32 = 30.0;
const TOOLS_H: f32 = 28.0;
const TAB_H: f32 = 24.0;
const COL_H: f32 = 22.0;
const SUB_BAR_H: f32 = 24.0;
const SPLIT_GAP: f32 = 5.0;
const WIDE_THRESHOLD: f32 = 680.0;

fn row_h() -> f32 {
    es(22.0)
}

/// Base degli id del menu contestuale e dei menu a tendina del pannello Sessioni.
pub const MENU_BASE: u32 = 62_000;
const M_AUTO_OFF: u32 = MENU_BASE + 1;
const M_AUTO_5: u32 = MENU_BASE + 2;
const M_AUTO_15: u32 = MENU_BASE + 3;
const M_AUTO_30: u32 = MENU_BASE + 4;
const M_AUTO_60: u32 = MENU_BASE + 5;
const M_AUTO_120: u32 = MENU_BASE + 6;

const M_GRP_PROGRAM: u32 = MENU_BASE + 10;
const M_GRP_USER: u32 = MENU_BASE + 11;
const M_GRP_MACHINE: u32 = MENU_BASE + 12;
const M_GRP_OSUSER: u32 = MENU_BASE + 13;
const M_GRP_STATUS: u32 = MENU_BASE + 14;
const M_GRP_NONE: u32 = MENU_BASE + 15;
const M_EXPAND_ALL: u32 = MENU_BASE + 16;
const M_COLLAPSE_ALL: u32 = MENU_BASE + 17;

const M_CTX_REFRESH: u32 = MENU_BASE + 30;
const M_CTX_COPY_ROW: u32 = MENU_BASE + 31;
const M_CTX_COPY_ID: u32 = MENU_BASE + 32;
const M_CTX_COPY_SQL: u32 = MENU_BASE + 33;
const M_CTX_INSERT_SQL: u32 = MENU_BASE + 34;
const M_CTX_DISCONNECT: u32 = MENU_BASE + 35;
const M_CTX_KILL: u32 = MENU_BASE + 36;
const M_CTX_COPY_TABLE: u32 = MENU_BASE + 37;

/// Azione restituita a `Explorer` in risposta a click, tasti o voci di menu.
#[derive(Clone, Debug)]
pub enum Action {
    None,
    /// Inizia un trascinamento (bordo sinistro del pannello o divisore interno).
    Capture,
    /// Nasconde il pannello Sessioni.
    Close,
    /// Chiede un refresh del quadro principale (aprendo la connessione con eventuale prompt password).
    Refresh,
    /// Chiede il dettaglio della sessione selezionata.
    FetchDetail,
    /// Inserisce il testo SQL nell'editor `.sql` attivo a sinistra.
    InsertSql(String),
    /// Chiede conferma all'utente ed esegue Disconnetti/Interrompi o Termina sulla sessione.
    ConfirmKill { row: Box<SessionRow>, kind: KillKind },
    /// Apre un menu a tendina o contestuale alle coordinate DIP indicate.
    Menu(Menu, f32, f32),
}

/// Disposizione tra quadro principale e quadro dettagli.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LayoutPref {
    #[default]
    Auto,
    /// Lista a sinistra, dettagli a destra (stile Toad classico su schermi ampi).
    Horizontal,
    /// Lista sopra, dettagli sotto (ideale in colonna laterale più stretta).
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DragKind {
    /// Bordo sinistro del pannello (`x0`, `w0`).
    LeftEdge(f32, f32),
    /// Divisore interno tra lista principale e dettagli.
    Splitter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditField {
    MainFilter,
    StatFilter,
}

/// Cache dell'evidenziazione sintattica SQL per la scheda `Istruzione corrente`.
#[derive(Default)]
struct SqlViewCache {
    raw: String,
    lines: Vec<String>,
    states: Vec<State>,
    wrapped: (usize, Vec<(usize, Range<usize>)>),
    scroll: f32,
}

impl SqlViewCache {
    fn sync(&mut self, text: &str) {
        if self.raw == text && !self.lines.is_empty() {
            return;
        }
        self.raw.clear();
        self.raw.push_str(text);
        self.scroll = 0.0;
        self.wrapped = (0, Vec::new());
        let src = if text.trim().is_empty() {
            tr("(nessuna istruzione SQL attiva per questa sessione)")
        } else {
            text
        };
        self.lines = src.lines().map(str::to_string).collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        let mut st = State::Normal;
        self.states = self
            .lines
            .iter()
            .map(|l| {
                let cur = st;
                st = syntax::highlight(Lang::Sql, l, st).1;
                cur
            })
            .collect();
    }
}

/// Stato completo della vista Analisi delle Sessioni.
pub struct SqlSessionsView {
    pub visible: bool,
    pub width: f32,
    rect: Rect,
    conn_name: String,
    engine: Engine,
    /// Intervallo di auto-refresh in secondi (`0` = spento).
    auto_secs: u32,
    layout_pref: LayoutPref,
    /// Frazione dello spazio assegnata al quadro principale (`0.22..=0.78`).
    split_frac: f32,
    fetch_details: bool,
    rac: bool,
    active_only: bool,
    group_by: GroupBy,
    main_tab: MainTab,
    detail_tab: DetailTab,
    stmt_sub_tab: StmtSubTab,
    /// Scorrimento orizzontale della striscia delle 11 schede di dettaglio (indice della prima).
    detail_tab_offset: usize,
    /// Gruppi chiusi dall'utente (per default i gruppi si aprono espansi).
    collapsed_groups: HashSet<String>,
    /// Nodi chiusi nell'albero Explain Plan (`plan_node.id`).
    collapsed_plan: HashSet<i64>,
    /// Chiave della sessione selezionata (mantenuta attraverso i refresh!).
    selected_key: Option<SessionKey>,
    /// Righe dell'albero sessioni costruite all'ultimo disegno/filtro.
    tree_rows: Vec<TreeRow>,
    sessions_cache: Vec<SessionRow>,
    tree_scroll: usize,
    main_grid_scroll: usize,
    main_grid_sel: Option<usize>,
    detail_scroll: usize,
    detail_sel: Option<usize>,
    plan_scroll: usize,
    plan_sel: Option<usize>,
    /// Testo del filtro rapido principale e del filtro statistiche.
    filter_text: String,
    stat_filter: String,
    editing: Option<EditField>,
    /// Connessioni già lette automaticamente una volta all'apertura.
    autoloaded: HashSet<String>,
    /// Messaggio locale (es. avviso connessione o esito ultimo comando Kill).
    banner: Option<(String, bool)>,
    drag: Option<DragKind>,
    sql_cache: SqlViewCache,
    last_detail_loaded: Option<(String, SessionKey, DetailTab, bool)>,
}

impl Default for SqlSessionsView {
    fn default() -> Self {
        Self {
            visible: false,
            width: DEFAULT_W,
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            conn_name: String::new(),
            engine: Engine::Generic,
            auto_secs: 0,
            layout_pref: LayoutPref::Auto,
            split_frac: 0.46,
            fetch_details: true,
            rac: true,
            active_only: false,
            group_by: GroupBy::Program,
            main_tab: MainTab::Sessions,
            detail_tab: DetailTab::CurrentStatement,
            stmt_sub_tab: StmtSubTab::Statement,
            detail_tab_offset: 0,
            collapsed_groups: HashSet::new(),
            collapsed_plan: HashSet::new(),
            selected_key: None,
            tree_rows: Vec::new(),
            sessions_cache: Vec::new(),
            tree_scroll: 0,
            main_grid_scroll: 0,
            main_grid_sel: None,
            detail_scroll: 0,
            detail_sel: None,
            plan_scroll: 0,
            plan_sel: None,
            filter_text: String::new(),
            stat_filter: String::new(),
            editing: None,
            autoloaded: HashSet::new(),
            banner: None,
            drag: None,
            sql_cache: SqlViewCache::default(),
            last_detail_loaded: None,
        }
    }
}

#[derive(Clone, Copy)]
struct PaneSplit {
    horizontal: bool,
    master: Rect,
    splitter: Rect,
    detail: Option<Rect>,
}

impl SqlSessionsView {
    /// Rettangolo della colonna destra dentro `panel` (esclusiva rispetto a `SchemaView`).
    pub fn strip(&self, panel: Rect) -> Option<Rect> {
        if !self.visible || panel.w < MIN_W + MIN_EDITOR_W {
            return None;
        }
        let w = self.width.clamp(MIN_W, panel.w - MIN_EDITOR_W).round();
        Some(Rect::new(panel.x + panel.w - w, panel.y, w, panel.h))
    }

    /// Nasconde il pannello, interrompe l'eventuale filtro in scrittura e chiude la connessione di
    /// monitoraggio dedicata.
    pub fn hide(&mut self) {
        self.visible = false;
        self.drag = None;
        self.editing = None;
        if !self.conn_name.is_empty() {
            mon::close(&self.conn_name);
        }
    }

    /// Periodo di auto-refresh in millisecondi (`Some` solo se il pannello è visibile e attivo).
    pub fn poll_ms(&self) -> Option<u32> {
        (self.visible && self.auto_secs > 0).then_some(self.auto_secs.saturating_mul(1000))
    }

    /// Modalità Oracle RAC (`GV$*`) attiva.
    pub fn is_rac(&self) -> bool {
        self.rac
    }

    /// Sta scrivendo in uno dei campi filtro in linea?
    pub fn filtering(&self) -> bool {
        self.visible && self.editing.is_some()
    }

    pub fn cancel_editing(&mut self) {
        self.editing = None;
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.w > 0.0 && (self.rect.contains(x, y) || self.over_edge(x, y))
    }

    pub fn over_edge(&self, x: f32, y: f32) -> bool {
        let r = self.rect;
        r.w > 0.0 && y >= r.y && y < r.y + r.h && (x - r.x).abs() <= 3.0
    }

    pub fn over_splitter(&self, x: f32, y: f32) -> bool {
        self.split_rects().detail.is_some() && self.split_rects().splitter.contains(x, y)
    }

    pub fn cursor_at(&self, x: f32, y: f32) -> CursorKind {
        if matches!(self.drag, Some(DragKind::LeftEdge(..))) || self.over_edge(x, y) {
            return CursorKind::SizeWE;
        }
        let sp = self.split_rects();
        if matches!(self.drag, Some(DragKind::Splitter)) || (sp.detail.is_some() && sp.splitter.contains(x, y)) {
            return if sp.horizontal { CursorKind::SizeWE } else { CursorKind::SizeNS };
        }
        if self.filter_box_rect().contains(x, y)
            || self.stat_filter_rect().is_some_and(|r| r.contains(x, y))
        {
            return CursorKind::IBeam;
        }
        if self.clickable(x, y) {
            return CursorKind::Hand;
        }
        CursorKind::Arrow
    }

    pub fn drag_to(&mut self, x: f32, y: f32) {
        match self.drag {
            Some(DragKind::LeftEdge(x0, w0)) => {
                self.width = (w0 - (x - x0)).max(MIN_W);
            }
            Some(DragKind::Splitter) => {
                let b = self.body_rect();
                if self.is_horizontal() {
                    if b.w > 80.0 {
                        self.split_frac = ((x - b.x) / b.w).clamp(0.24, 0.76);
                    }
                } else if b.h > 80.0 {
                    self.split_frac = ((y - b.y) / b.h).clamp(0.22, 0.78);
                }
            }
            None => {}
        }
    }

    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    fn is_horizontal(&self) -> bool {
        match self.layout_pref {
            LayoutPref::Auto => self.rect.w >= WIDE_THRESHOLD,
            LayoutPref::Horizontal => true,
            LayoutPref::Vertical => false,
        }
    }

    fn header_rect(&self) -> Rect {
        Rect::new(self.rect.x, self.rect.y, self.rect.w, HEADER_H)
    }

    fn tools_rect(&self) -> Rect {
        Rect::new(self.rect.x, self.rect.y + HEADER_H, self.rect.w, TOOLS_H)
    }

    fn banner_h(&self) -> f32 {
        if self.banner.is_some() { 22.0 } else { 0.0 }
    }

    fn banner_rect(&self) -> Option<Rect> {
        self.banner.as_ref().map(|_| Rect::new(self.rect.x, self.rect.y + HEADER_H + TOOLS_H, self.rect.w, 22.0))
    }

    fn body_rect(&self) -> Rect {
        let top = HEADER_H + TOOLS_H + self.banner_h();
        Rect::new(self.rect.x + 1.0, self.rect.y + top, (self.rect.w - 1.0).max(0.0), (self.rect.h - top).max(0.0))
    }

    fn split_rects(&self) -> PaneSplit {
        let b = self.body_rect();
        let horizontal = self.is_horizontal();
        if !self.fetch_details || b.w <= 0.0 || b.h <= 0.0 {
            return PaneSplit { horizontal, master: b, splitter: Rect::new(0.0, 0.0, 0.0, 0.0), detail: None };
        }
        if horizontal {
            let mw = ((b.w - SPLIT_GAP) * self.split_frac).round().clamp(140.0, (b.w - SPLIT_GAP - 140.0).max(140.0));
            let dw = (b.w - mw - SPLIT_GAP).max(0.0);
            PaneSplit {
                horizontal,
                master: Rect::new(b.x, b.y, mw, b.h),
                splitter: Rect::new(b.x + mw, b.y, SPLIT_GAP, b.h),
                detail: Some(Rect::new(b.x + mw + SPLIT_GAP, b.y, dw, b.h)),
            }
        } else {
            let mh = ((b.h - SPLIT_GAP) * self.split_frac).round().clamp(110.0, (b.h - SPLIT_GAP - 110.0).max(110.0));
            let dh = (b.h - mh - SPLIT_GAP).max(0.0);
            PaneSplit {
                horizontal,
                master: Rect::new(b.x, b.y, b.w, mh),
                splitter: Rect::new(b.x, b.y + mh, b.w, SPLIT_GAP),
                detail: Some(Rect::new(b.x, b.y + mh + SPLIT_GAP, b.w, dh)),
            }
        }
    }

    // ---------- pulsanti intestazione e toolbar ----------

    fn close_btn(&self) -> Rect {
        let h = self.header_rect();
        Rect::new(h.x + h.w - 28.0, h.y + 4.0, 24.0, h.h - 8.0)
    }

    fn refresh_btn(&self) -> Rect {
        let h = self.header_rect();
        Rect::new(h.x + h.w - 54.0, h.y + 4.0, 24.0, h.h - 8.0)
    }

    fn flip_btn(&self) -> Rect {
        let h = self.header_rect();
        Rect::new(h.x + h.w - 80.0, h.y + 4.0, 24.0, h.h - 8.0)
    }

    fn auto_btn(&self) -> Rect {
        let h = self.header_rect();
        let w = if self.auto_secs > 0 { 52.0 } else { 44.0 };
        Rect::new(h.x + h.w - 84.0 - w, h.y + 4.0, w, h.h - 8.0)
    }

    fn kill_btn(&self) -> Rect {
        let t = self.tools_rect();
        Rect::new(t.x + t.w - 66.0, t.y + 3.0, 62.0, t.h - 6.0)
    }

    fn has_disconnect_btn(&self) -> bool {
        KillKind::DisconnectOrCancel.supported(self.engine)
    }

    fn disconnect_btn(&self) -> Option<Rect> {
        if !self.has_disconnect_btn() {
            return None;
        }
        let k = self.kill_btn();
        let w = 74.0;
        (self.rect.w >= 430.0).then(|| Rect::new(k.x - w - 4.0, k.y, w, k.h))
    }

    fn rac_btn(&self) -> Option<Rect> {
        if self.engine != Engine::Oracle || self.rect.w < 490.0 {
            return None;
        }
        let right = self.disconnect_btn().unwrap_or_else(|| self.kill_btn()).x;
        Some(Rect::new(right - 46.0, self.tools_rect().y + 3.0, 42.0, TOOLS_H - 6.0))
    }

    fn details_btn(&self) -> Rect {
        let right = self
            .rac_btn()
            .or_else(|| self.disconnect_btn())
            .unwrap_or_else(|| self.kill_btn())
            .x;
        Rect::new(right - 60.0, self.tools_rect().y + 3.0, 56.0, TOOLS_H - 6.0)
    }

    fn group_btn(&self) -> Option<Rect> {
        if self.main_tab != MainTab::Sessions || self.rect.w < 400.0 {
            return None;
        }
        let right = self.details_btn().x;
        let w = group_pill_w();
        Some(Rect::new(right - w - 4.0, self.tools_rect().y + 3.0, w, TOOLS_H - 6.0))
    }

    fn active_only_btn(&self) -> Option<Rect> {
        if self.main_tab != MainTab::Sessions {
            return None;
        }
        let right = self.group_btn().unwrap_or_else(|| self.details_btn()).x;
        Some(Rect::new(right - 52.0, self.tools_rect().y + 3.0, 48.0, TOOLS_H - 6.0))
    }

    fn filter_box_rect(&self) -> Rect {
        let t = self.tools_rect();
        let right = self
            .active_only_btn()
            .or_else(|| self.group_btn())
            .unwrap_or_else(|| self.details_btn())
            .x;
        let w = (right - (t.x + 8.0) - 6.0).clamp(64.0, 220.0);
        Rect::new(t.x + 8.0, t.y + 3.0, w, t.h - 6.0)
    }

    fn filter_clear_rect(&self) -> Option<Rect> {
        if self.filter_text.is_empty() {
            return None;
        }
        let f = self.filter_box_rect();
        Some(Rect::new(f.x + f.w - 18.0, f.y, 18.0, f.h))
    }

    fn main_tab_rects(&self) -> Vec<(MainTab, Rect)> {
        let m = self.split_rects().master;
        let y = m.y;
        let mut x = m.x + 4.0;
        let each = ((m.w - 8.0) / MainTab::ALL.len() as f32).clamp(52.0, 118.0);
        MainTab::ALL
            .into_iter()
            .map(|tab| {
                let r = Rect::new(x, y, each, TAB_H);
                x += each + 2.0;
                (tab, r)
            })
            .collect()
    }

    /// Rettangoli visibili delle 11 schede di dettaglio, più eventuali frecce `‹` / `›` quando lo
    /// spazio orizzontale non basta a mostrarle tutte insieme.
    fn detail_tab_strip(&self) -> (Vec<(DetailTab, Rect)>, Option<Rect>, Option<Rect>) {
        let Some(det) = self.split_rects().detail else {
            return (Vec::new(), None, None);
        };
        let nav_w = 20.0;
        let mut x = det.x + 4.0;
        let left_btn = (self.detail_tab_offset > 0).then(|| {
            let r = Rect::new(x, det.y, nav_w, TAB_H);
            x += nav_w + 2.0;
            r
        });
        let right_limit = det.x + det.w - 4.0;
        let mut out = Vec::new();
        let mut more_right = false;
        for (idx, tab) in DetailTab::ALL.into_iter().enumerate().skip(self.detail_tab_offset) {
            let tw = (tab.label().chars().count() as f32 * 6.8 + 18.0).clamp(54.0, 136.0);
            let reserve = if idx + 1 < DetailTab::ALL.len() { nav_w + 2.0 } else { 0.0 };
            if x + tw + reserve > right_limit && !out.is_empty() {
                more_right = true;
                break;
            }
            out.push((tab, Rect::new(x, det.y, tw.min((right_limit - x).max(36.0)), TAB_H)));
            x += tw + 2.0;
        }
        let right_btn = more_right.then(|| Rect::new(right_limit - nav_w, det.y, nav_w, TAB_H));
        (out, left_btn, right_btn)
    }

    fn detail_content_rect(&self) -> Option<Rect> {
        let det = self.split_rects().detail?;
        Some(Rect::new(det.x, det.y + TAB_H, det.w, (det.h - TAB_H).max(0.0)))
    }

    fn stmt_action_rects(&self) -> Option<(Rect, Rect, Option<Rect>)> {
        if self.detail_tab != DetailTab::CurrentStatement {
            return None;
        }
        let c = self.detail_content_rect()?;
        let copy = Rect::new(c.x + c.w - 196.0, c.y + 2.0, 74.0, SUB_BAR_H - 4.0);
        let ins = Rect::new(c.x + c.w - 118.0, c.y + 2.0, 112.0, SUB_BAR_H - 4.0);
        let explain = (self.stmt_sub_tab == StmtSubTab::ExplainPlan && c.w >= 340.0)
            .then(|| Rect::new((copy.x - 118.0).max(c.x + 6.0), c.y + 2.0, 114.0, SUB_BAR_H - 4.0));
        Some((copy, ins, explain))
    }

    fn stmt_sub_tab_rects(&self) -> Vec<(StmtSubTab, Rect)> {
        let Some(c) = self.detail_content_rect().filter(|_| self.detail_tab == DetailTab::CurrentStatement) else {
            return Vec::new();
        };
        let y = (c.y + c.h - SUB_BAR_H).max(c.y + SUB_BAR_H);
        let mut x = c.x + 4.0;
        let each = ((c.w - 8.0) / 3.0).clamp(70.0, 148.0);
        StmtSubTab::ALL
            .into_iter()
            .map(|st| {
                let r = Rect::new(x, y, each, SUB_BAR_H);
                x += each + 2.0;
                (st, r)
            })
            .collect()
    }

    fn stat_filter_rect(&self) -> Option<Rect> {
        if self.detail_tab != DetailTab::Statistics {
            return None;
        }
        let c = self.detail_content_rect()?;
        Some(Rect::new(c.x + 8.0, c.y + 3.0, (c.w - 16.0).clamp(80.0, 240.0), SUB_BAR_H - 4.0))
    }

    // ---------- selezione e richieste worker ----------

    /// Sessione attualmente selezionata (se presente nell'ultimo elenco ricevuto).
    pub fn selected_session(&self) -> Option<&SessionRow> {
        let key = self.selected_key.as_ref()?;
        self.sessions_cache.iter().find(|s| s.key.same_session(key))
    }

    fn ensure_selection(&mut self) {
        if let Some(k) = &self.selected_key
            && let Some(found) = self.sessions_cache.iter().find(|s| s.key.same_session(k))
        {
            self.selected_key = Some(found.key.clone());
            return;
        }
        // Preseleziona la prima sessione visibile nell'albero (o la prima in assoluto).
        let first_visible = self.tree_rows.iter().find_map(|r| match r {
            TreeRow::Session { index, .. } => self.sessions_cache.get(*index).map(|s| s.key.clone()),
            TreeRow::Group { .. } => None,
        });
        self.selected_key = first_visible.or_else(|| self.sessions_cache.first().map(|s| s.key.clone()));
    }

    /// Sincronizza la connessione attiva e avvia il primo caricamento silenzioso se possibile.
    pub fn sync_connection(&mut self, conn: Option<&SqlConnection>, cfg: &SqlConfig) {
        let next_name = conn.map(|c| c.name.trim().to_string()).unwrap_or_default();
        let next_engine = conn.map_or(Engine::Generic, SqlConnection::engine);
        if next_name != self.conn_name {
            if !self.conn_name.is_empty() {
                mon::close(&self.conn_name);
            }
            self.conn_name = next_name;
            self.engine = next_engine;
            self.sessions_cache.clear();
            self.tree_rows.clear();
            self.selected_key = None;
            self.tree_scroll = 0;
            self.main_grid_scroll = 0;
            self.detail_scroll = 0;
            self.banner = None;
            self.last_detail_loaded = None;
        } else {
            self.engine = next_engine;
        }
        if !self.visible {
            return;
        }
        if let Some(c) = conn {
            if !supports_sessions(c.engine()) {
                self.banner = Some((tr("Questo motore non espone sessioni server analizzabili.").into(), false));
                return;
            }
            let name = c.name.trim();
            if let Some(res) = mon::take_kill_notice(name) {
                match res {
                    Ok(msg) => self.banner = Some((msg, false)),
                    Err(err) => self.banner = Some((err, true)),
                }
            } else if !self.autoloaded.contains(name) && monitor_quiet(c) {
                self.autoloaded.insert(name.to_string());
                self.request_main(c, cfg, None);
            }
        }
    }

    /// Chiede al worker di rileggere la scheda principale corrente (con eventuale prompt password).
    pub fn request_main(&mut self, conn: &SqlConnection, _cfg: &SqlConfig, ask: Option<(Window, &Theme)>) {
        if !supports_sessions(conn.engine()) {
            self.banner = Some((tr("Questo motore non espone sessioni server analizzabili.").into(), false));
            return;
        }
        let name = conn.name.trim();
        self.autoloaded.insert(name.to_string());
        match monitor_connect_string(conn, ask) {
            Ok(cs) => {
                self.banner = None;
                self.last_detail_loaded = None;
                if let Err(e) = mon::refresh_main(name, conn.engine(), cs, self.main_tab, self.rac) {
                    self.banner = Some((e, true));
                }
            }
            Err(e) if e.is_empty() => {}
            Err(e) => self.banner = Some((e, true)),
        }
    }

    /// Chiede il dettaglio della sessione selezionata (senza aprire finestre di password se già
    /// connesso).
    pub fn request_detail(&mut self, conn: &SqlConnection, ask: Option<(Window, &Theme)>) {
        if !self.fetch_details || !supports_sessions(conn.engine()) {
            return;
        }
        let Some(row) = self.selected_session().cloned() else { return };
        let name = conn.name.trim();
        let stamp = (name.to_string(), row.key.clone(), self.detail_tab, self.rac);
        match monitor_connect_string(conn, ask) {
            Ok(cs) => {
                self.last_detail_loaded = Some(stamp);
                let _ = mon::fetch_detail(name, conn.engine(), cs, self.detail_tab, row.key, self.rac);
            }
            Err(e) if e.is_empty() => {}
            Err(e) => self.banner = Some((e, true)),
        }
    }

    /// Esegue il comando confermato dall'utente sulla sessione selezionata.
    pub fn execute_kill(&mut self, conn: &SqlConnection, row: &SessionRow, kind: KillKind, ask: Option<(Window, &Theme)>) {
        let sql = match kill_sql(conn.engine(), kind, &row.key, self.rac) {
            Ok(s) => s,
            Err(e) => {
                self.banner = Some((e, true));
                return;
            }
        };
        match monitor_connect_string(conn, ask) {
            Ok(cs) => {
                if let Err(e) = mon::run_kill(conn.name.trim(), conn.engine(), cs, sql, self.main_tab, self.rac) {
                    self.banner = Some((e, true));
                }
            }
            Err(e) if e.is_empty() => {}
            Err(e) => self.banner = Some((e, true)),
        }
    }

    fn rebuild_tree(&mut self) {
        self.tree_rows = build_tree(
            &self.sessions_cache,
            &self.filter_text,
            self.active_only,
            self.group_by,
            &self.collapsed_groups,
        );
        self.ensure_selection();
    }

    // ---------- interazione mouse ----------

    fn main_list_rect(&self) -> Rect {
        let m = self.split_rects().master;
        let top = TAB_H + COL_H;
        Rect::new(m.x, m.y + top, m.w, (m.h - top).max(0.0))
    }

    fn tree_row_at(&self, x: f32, y: f32) -> Option<usize> {
        if self.main_tab != MainTab::Sessions {
            return None;
        }
        let l = self.main_list_rect();
        if !l.contains(x, y) {
            return None;
        }
        let i = self.tree_scroll + ((y - l.y) / row_h()).floor() as usize;
        (i < self.tree_rows.len()).then_some(i)
    }

    pub fn clickable(&self, x: f32, y: f32) -> bool {
        if self.close_btn().contains(x, y)
            || self.refresh_btn().contains(x, y)
            || self.flip_btn().contains(x, y)
            || self.auto_btn().contains(x, y)
            || self.details_btn().contains(x, y)
            || self.active_only_btn().is_some_and(|r| r.contains(x, y))
            || self.group_btn().is_some_and(|r| r.contains(x, y))
            || self.rac_btn().is_some_and(|r| r.contains(x, y))
            || self.filter_clear_rect().is_some_and(|r| r.contains(x, y))
        {
            return true;
        }
        if self.selected_session().is_some()
            && (self.kill_btn().contains(x, y) || self.disconnect_btn().is_some_and(|r| r.contains(x, y)))
        {
            return true;
        }
        if self.main_tab_rects().iter().any(|(_, r)| r.contains(x, y)) {
            return true;
        }
        let (dtabs, lnav, rnav) = self.detail_tab_strip();
        if dtabs.iter().any(|(_, r)| r.contains(x, y))
            || lnav.is_some_and(|r| r.contains(x, y))
            || rnav.is_some_and(|r| r.contains(x, y))
        {
            return true;
        }
        if let Some((c, i, ex)) = self.stmt_action_rects()
            && (c.contains(x, y) || i.contains(x, y) || ex.is_some_and(|r| r.contains(x, y)))
        {
            return true;
        }
        if self.stmt_sub_tab_rects().iter().any(|(_, r)| r.contains(x, y)) {
            return true;
        }
        self.tree_row_at(x, y).is_some()
    }

    pub fn hover_key(&self, x: f32, y: f32) -> u32 {
        if self.over_edge(x, y) {
            return 1;
        }
        if self.over_splitter(x, y) {
            return 2;
        }
        for (k, r) in [
            (3, self.close_btn()),
            (4, self.refresh_btn()),
            (5, self.flip_btn()),
            (6, self.auto_btn()),
            (7, self.details_btn()),
            (8, self.kill_btn()),
        ] {
            if r.contains(x, y) {
                return k;
            }
        }
        if self.disconnect_btn().is_some_and(|r| r.contains(x, y)) {
            return 9;
        }
        if self.rac_btn().is_some_and(|r| r.contains(x, y)) {
            return 10;
        }
        if self.group_btn().is_some_and(|r| r.contains(x, y)) {
            return 11;
        }
        if self.active_only_btn().is_some_and(|r| r.contains(x, y)) {
            return 12;
        }
        if let Some((i, _)) = self.main_tab_rects().iter().enumerate().find(|(_, (_, r))| r.contains(x, y)) {
            return 20 + i as u32;
        }
        let (dtabs, lnav, rnav) = self.detail_tab_strip();
        if lnav.is_some_and(|r| r.contains(x, y)) {
            return 40;
        }
        if rnav.is_some_and(|r| r.contains(x, y)) {
            return 41;
        }
        if let Some((i, _)) = dtabs.iter().enumerate().find(|(_, (_, r))| r.contains(x, y)) {
            return 50 + i as u32;
        }
        if let Some(i) = self.tree_row_at(x, y) {
            return 200 + i as u32;
        }
        // Righe delle griglie e dei dettagli: una chiave per mezza riga, così l'hover della riga
        // si ridisegna appena il mouse cambia riga.
        let half = row_h() / 2.0;
        let l = self.main_list_rect();
        if self.main_tab != MainTab::Sessions && l.contains(x, y) {
            return 10_000 + ((y - l.y) / half) as u32;
        }
        if let Some(c) = self.detail_content_rect().filter(|c| c.contains(x, y)) {
            return 20_000 + ((y - c.y) / half) as u32;
        }
        0
    }

    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, Cow<'static, str>)> {
        if self.close_btn().contains(x, y) {
            return Some((self.close_btn(), tr("Nascondi l'analisi delle sessioni").into()));
        }
        if self.refresh_btn().contains(x, y) {
            return Some((self.refresh_btn(), tr("Aggiorna le sessioni e i dettagli").into()));
        }
        if self.flip_btn().contains(x, y) {
            return Some((self.flip_btn(), tr("Inverti disposizione lista / dettagli (affiancata o impilata)").into()));
        }
        if self.auto_btn().contains(x, y) {
            return Some((self.auto_btn(), tr("Intervallo di aggiornamento automatico").into()));
        }
        if self.details_btn().contains(x, y) {
            return Some((self.details_btn(), tr("Mostra o nascondi il riquadro dei dettagli della sessione").into()));
        }
        if let Some(r) = self.rac_btn().filter(|r| r.contains(x, y)) {
            return Some((r, tr("Usa le viste cluster GV$ (Oracle RAC) invece di V$").into()));
        }
        if let Some(r) = self.group_btn().filter(|r| r.contains(x, y)) {
            return Some((r, tr("Cambia il raggruppamento dell'albero sessioni").into()));
        }
        if let Some(r) = self.active_only_btn().filter(|r| r.contains(x, y)) {
            return Some((r, tr("Mostra solo le sessioni con stato ACTIVE").into()));
        }
        if let Some(r) = self.disconnect_btn().filter(|r| r.contains(x, y)) {
            let tip = match self.engine {
                Engine::Oracle => tr("Disconnetti la sessione selezionata a fine transazione (ALTER SYSTEM DISCONNECT SESSION)"),
                Engine::Postgres => tr("Interrompi la query corrente della sessione selezionata (pg_cancel_backend)"),
                _ => tr("Interrompi la query corrente della sessione selezionata (KILL QUERY)"),
            };
            return Some((r, tip.into()));
        }
        if self.kill_btn().contains(x, y) {
            return Some((self.kill_btn(), tr("Termina la sessione selezionata (con richiesta di conferma)").into()));
        }
        if let Some(i) = self.tree_row_at(x, y)
            && let Some(TreeRow::Session { index: idx, .. }) = self.tree_rows.get(i)
            && let Some(s) = self.sessions_cache.get(*idx)
            && (!s.wait_event.is_empty() || s.blocking_sid.is_some())
        {
            let mut tip = format!("{} · {}", s.key.display_id(self.rac), s.username);
            if let Some(bsid) = s.blocking_sid {
                tip.push_str(&format!(" · {}: {bsid}", tr("Bloccata da")));
            }
            if !s.wait_event.is_empty() {
                tip.push_str(&format!(" · {}: {}", tr("Attesa"), s.wait_event));
            }
            let l = self.main_list_rect();
            let ry = l.y + (i - self.tree_scroll) as f32 * row_h();
            return Some((Rect::new(l.x, ry, l.w, row_h()), tip.into()));
        }
        None
    }

    pub fn mouse_down(&mut self, x: f32, y: f32) -> Action {
        if self.over_edge(x, y) {
            self.drag = Some(DragKind::LeftEdge(x, self.rect.w.max(self.width)));
            return Action::Capture;
        }
        if self.over_splitter(x, y) {
            self.drag = Some(DragKind::Splitter);
            return Action::Capture;
        }
        // Gestione focus campi di testo in linea.
        if self.filter_clear_rect().is_some_and(|r| r.contains(x, y)) {
            self.filter_text.clear();
            self.rebuild_tree();
            return Action::None;
        }
        if self.filter_box_rect().contains(x, y) {
            self.editing = Some(EditField::MainFilter);
            return Action::None;
        }
        if self.stat_filter_rect().is_some_and(|r| r.contains(x, y)) {
            self.editing = Some(EditField::StatFilter);
            return Action::None;
        }
        self.editing = None;

        if self.close_btn().contains(x, y) {
            return Action::Close;
        }
        if self.refresh_btn().contains(x, y) {
            return Action::Refresh;
        }
        if self.flip_btn().contains(x, y) {
            self.layout_pref = if self.is_horizontal() {
                LayoutPref::Vertical
            } else {
                LayoutPref::Horizontal
            };
            return Action::None;
        }
        if self.auto_btn().contains(x, y) {
            let b = self.auto_btn();
            return Action::Menu(self.auto_refresh_menu(), b.x, b.y + b.h);
        }
        if self.details_btn().contains(x, y) {
            self.fetch_details = !self.fetch_details;
            return if self.fetch_details { Action::FetchDetail } else { Action::None };
        }
        if self.rac_btn().is_some_and(|r| r.contains(x, y)) {
            self.rac = !self.rac;
            self.last_detail_loaded = None;
            return Action::Refresh;
        }
        if let Some(b) = self.group_btn().filter(|r| r.contains(x, y)) {
            return Action::Menu(self.group_menu(), b.x, b.y + b.h);
        }
        if self.active_only_btn().is_some_and(|r| r.contains(x, y)) {
            self.active_only = !self.active_only;
            self.tree_scroll = 0;
            self.rebuild_tree();
            return Action::None;
        }
        if self.disconnect_btn().is_some_and(|r| r.contains(x, y)) {
            if let Some(row) = self.selected_session().cloned() {
                return Action::ConfirmKill { row: Box::new(row), kind: KillKind::DisconnectOrCancel };
            }
            return Action::None;
        }
        if self.kill_btn().contains(x, y) {
            if let Some(row) = self.selected_session().cloned() {
                return Action::ConfirmKill { row: Box::new(row), kind: KillKind::KillImmediate };
            }
            return Action::None;
        }

        // Schede principali (4).
        for (tab, r) in self.main_tab_rects() {
            if r.contains(x, y) {
                if self.main_tab != tab {
                    self.main_tab = tab;
                    self.main_grid_scroll = 0;
                    self.main_grid_sel = None;
                    return Action::Refresh;
                }
                return Action::None;
            }
        }

        // Striscia delle 11 schede di dettaglio.
        let (dtabs, lnav, rnav) = self.detail_tab_strip();
        if lnav.is_some_and(|r| r.contains(x, y)) {
            self.detail_tab_offset = self.detail_tab_offset.saturating_sub(2);
            return Action::None;
        }
        if rnav.is_some_and(|r| r.contains(x, y)) {
            self.detail_tab_offset = (self.detail_tab_offset + 2).min(DetailTab::ALL.len().saturating_sub(1));
            return Action::None;
        }
        for (tab, r) in dtabs {
            if r.contains(x, y) {
                if self.detail_tab != tab {
                    self.detail_tab = tab;
                    self.detail_scroll = 0;
                    self.detail_sel = None;
                    self.plan_scroll = 0;
                    self.last_detail_loaded = None;
                    return Action::FetchDetail;
                }
                return Action::None;
            }
        }

        // Pulsanti azione e sotto-schede di `Istruzione corrente`.
        if let Some((copy_r, ins_r, exp_r)) = self.stmt_action_rects() {
            if copy_r.contains(x, y) {
                if let Some(sql) = self.current_statement_sql()
                    && !sql.trim().is_empty()
                {
                    clipboard::set_text(&sql);
                }
                return Action::None;
            }
            if ins_r.contains(x, y) {
                if let Some(sql) = self.current_statement_sql()
                    && !sql.trim().is_empty()
                {
                    return Action::InsertSql(ensure_trailing_newline(&sql));
                }
                return Action::None;
            }
            if exp_r.is_some_and(|r| r.contains(x, y)) {
                if let Some(sql) = self.current_statement_sql()
                    && !sql.trim().is_empty()
                {
                    let snippet = editor_explain_snippet(self.engine, &sql);
                    return Action::InsertSql(ensure_trailing_newline(&snippet));
                }
                return Action::None;
            }
        }
        for (st, r) in self.stmt_sub_tab_rects() {
            if r.contains(x, y) {
                self.stmt_sub_tab = st;
                return Action::None;
            }
        }

        // Click su righe dell'albero sessioni.
        if let Some(i) = self.tree_row_at(x, y) {
            match self.tree_rows.get(i).cloned() {
                Some(TreeRow::Group { name, .. }) => {
                    if !self.collapsed_groups.remove(&name) {
                        self.collapsed_groups.insert(name);
                    }
                    self.rebuild_tree();
                    return Action::None;
                }
                Some(TreeRow::Session { index: idx, .. }) => {
                    if let Some(s) = self.sessions_cache.get(idx) {
                        let changed = self.selected_key.as_ref() != Some(&s.key);
                        self.selected_key = Some(s.key.clone());
                        if changed {
                            self.detail_scroll = 0;
                            self.detail_sel = None;
                            self.plan_scroll = 0;
                            self.collapsed_plan.clear();
                            self.last_detail_loaded = None;
                            return Action::FetchDetail;
                        }
                    }
                    return Action::None;
                }
                None => {}
            }
        }

        // Click su griglia principale non-Sessions.
        if self.main_tab != MainTab::Sessions {
            let l = self.main_list_rect();
            if l.contains(x, y) {
                let row = self.main_grid_scroll + ((y - l.y) / row_h()).floor() as usize;
                self.main_grid_sel = Some(row);
                return Action::None;
            }
        }

        // Click nell'albero Explain Plan (espandi/comprimi passo) o nelle righe di dettaglio.
        if let Some(c) = self.detail_content_rect().filter(|c| c.contains(x, y)) {
            if self.detail_tab == DetailTab::CurrentStatement && self.stmt_sub_tab == StmtSubTab::ExplainPlan {
                let plan_area = Rect::new(c.x, c.y + SUB_BAR_H + COL_H, c.w, (c.h - 2.0 * SUB_BAR_H - COL_H).max(0.0));
                if plan_area.contains(x, y) {
                    let snap = mon::snapshot(&self.conn_name);
                    if let Some(DetailPayload::Statement(st)) = snap.detail_data {
                        let vis = visible_plan_nodes(&st.plan, &self.collapsed_plan);
                        let idx = self.plan_scroll + ((y - plan_area.y) / row_h()).floor() as usize;
                        if let Some(&node_i) = vis.get(idx) {
                            self.plan_sel = Some(idx);
                            let n = &st.plan[node_i];
                            if n.has_children {
                                let id = n.id;
                                if !self.collapsed_plan.remove(&id) {
                                    self.collapsed_plan.insert(id);
                                }
                            }
                        }
                    }
                }
                return Action::None;
            }
            let top_off = match self.detail_tab {
                DetailTab::Statistics => SUB_BAR_H + COL_H,
                DetailTab::Session | DetailTab::Process | DetailTab::Io => COL_H,
                DetailTab::CurrentStatement => SUB_BAR_H,
                _ => COL_H,
            };
            let area = Rect::new(c.x, c.y + top_off, c.w, (c.h - top_off).max(0.0));
            if area.contains(x, y) {
                let idx = self.detail_scroll + ((y - area.y) / row_h()).floor() as usize;
                self.detail_sel = Some(idx);
            }
        }
        Action::None
    }

    /// Doppio click: su `Cursori aperti` inserisce l'SQL del cursore nell'editor; su `Sessioni`
    /// apre/passa a `Istruzione corrente`.
    pub fn double_click(&mut self, x: f32, y: f32) -> Action {
        if let Some(i) = self.tree_row_at(x, y)
            && let Some(TreeRow::Session { index: idx, .. }) = self.tree_rows.get(i)
            && let Some(s) = self.sessions_cache.get(*idx)
        {
            self.selected_key = Some(s.key.clone());
            self.fetch_details = true;
            self.detail_tab = DetailTab::CurrentStatement;
            self.last_detail_loaded = None;
            return Action::FetchDetail;
        }
        if self.detail_tab == DetailTab::OpenCursors
            && let Some(c) = self.detail_content_rect().filter(|c| c.contains(x, y))
            && let Some(DetailPayload::Grid(g)) = mon::snapshot(&self.conn_name).detail_data
        {
            let area = Rect::new(c.x, c.y + COL_H, c.w, (c.h - COL_H).max(0.0));
            if area.contains(x, y) {
                let idx = self.detail_scroll + ((y - area.y) / row_h()).floor() as usize;
                if let Some(row) = g.rows.get(idx)
                    && let Some(sql) = row.last()
                    && !sql.trim().is_empty()
                {
                    return Action::InsertSql(ensure_trailing_newline(sql));
                }
            }
        }
        Action::None
    }

    pub fn wheel(&mut self, x: f32, y: f32, delta: i32) {
        let step = -(delta as isize) / 40;
        if step == 0 {
            return;
        }
        // Rotella sulla striscia delle 11 schede di dettaglio: scorre le schede!
        if let Some(det) = self.split_rects().detail
            && Rect::new(det.x, det.y, det.w, TAB_H).contains(x, y)
        {
            self.detail_tab_offset = (self.detail_tab_offset as isize + step)
                .clamp(0, DetailTab::ALL.len().saturating_sub(2) as isize) as usize;
            return;
        }
        if self.split_rects().master.contains(x, y) {
            if self.main_tab == MainTab::Sessions {
                let vis = (self.main_list_rect().h / row_h()).floor().max(1.0) as usize;
                let max = self.tree_rows.len().saturating_sub(vis) as isize;
                self.tree_scroll = (self.tree_scroll as isize + step).clamp(0, max) as usize;
            } else {
                self.main_grid_scroll = (self.main_grid_scroll as isize + step).max(0) as usize;
            }
            return;
        }
        if let Some(det) = self.split_rects().detail.filter(|r| r.contains(x, y)) {
            let _ = det;
            if self.detail_tab == DetailTab::CurrentStatement {
                match self.stmt_sub_tab {
                    StmtSubTab::Statement => {
                        self.sql_cache.scroll = (self.sql_cache.scroll + step as f32 * 36.0).max(0.0);
                    }
                    StmtSubTab::ExplainPlan => {
                        self.plan_scroll = (self.plan_scroll as isize + step).max(0) as usize;
                    }
                    StmtSubTab::Information => {
                        self.detail_scroll = (self.detail_scroll as isize + step).max(0) as usize;
                    }
                }
            } else {
                self.detail_scroll = (self.detail_scroll as isize + step).max(0) as usize;
            }
        }
    }

    // ---------- tastiera (campi filtro in linea) ----------

    pub fn filter_key(&mut self, vk: u16) -> Option<Action> {
        let field = self.editing?;
        match vk {
            0x0D => {
                self.editing = None;
                Some(Action::None)
            }
            0x1B => {
                self.editing = None;
                Some(Action::None)
            }
            0x08 => {
                match field {
                    EditField::MainFilter => {
                        self.filter_text.pop();
                        self.tree_scroll = 0;
                        self.rebuild_tree();
                    }
                    EditField::StatFilter => {
                        self.stat_filter.pop();
                        self.detail_scroll = 0;
                    }
                }
                Some(Action::None)
            }
            0x23..=0x28 | 0x2E => Some(Action::None),
            _ => None,
        }
    }

    pub fn filter_char(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        match self.editing {
            Some(EditField::MainFilter) => {
                self.filter_text.push(ch);
                self.tree_scroll = 0;
                self.rebuild_tree();
            }
            Some(EditField::StatFilter) => {
                self.stat_filter.push(ch);
                self.detail_scroll = 0;
            }
            None => {}
        }
    }
}

/// Larghezza del pulsante «Raggruppa» ricavata dal più lungo dei suoi valori («Programma ▾»,
/// «Utente OS ▾», «Program ▾»…), non da una misura fissa: nessun valore resta tagliato.
fn group_pill_w() -> f32 {
    let chars = GroupBy::ALL.iter().map(|g| g.label().chars().count()).max().unwrap_or(8);
    pill_w_for(chars + 2)
}

/// Larghezza di un pulsante con `chars` caratteri (compreso « ▾»): 8 DIP a carattere più margini.
fn pill_w_for(chars: usize) -> f32 {
    (chars as f32 * 8.0 + 16.0).max(74.0)
}

fn grid_to_tsv(g: &GridData) -> String {
    let mut out = g.columns.join("\t");
    out.push('\n');
    for r in &g.rows {
        out.push_str(&r.join("\t"));
        out.push('\n');
    }
    out
}

fn ensure_trailing_newline(s: &str) -> String {
    let mut out = s.trim_end().to_string();
    out.push('\n');
    out
}

/// Colori per il dialogo di conferma `Window::confirm`.
pub fn prompt_colors(t: &Theme) -> PromptColors {
    PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql_sessions::SessionStatus;

    #[test]
    fn hover_key_changes_with_grid_and_detail_rows() {
        let mut v = SqlSessionsView { rect: Rect::new(0.0, 0.0, 900.0, 800.0), main_tab: MainTab::Locks, ..Default::default() };
        let l = v.main_list_rect();
        let x = l.x + 20.0;
        let a = v.hover_key(x, l.y + 1.0);
        let b = v.hover_key(x, l.y + row_h() + 1.0);
        assert!(a >= 10_000 && b > a);
        let c = v.detail_content_rect().unwrap();
        let k = v.hover_key(c.x + 20.0, c.y + 1.0);
        assert!(k >= 20_000);
        assert_ne!(k, v.hover_key(c.x + 20.0, c.y + row_h() + 1.0));
        // Sulla scheda Sessioni la lista vuota non dà chiavi di riga della griglia.
        v.main_tab = MainTab::Sessions;
        assert_eq!(v.hover_key(x, l.y + 1.0), 0);
    }

    #[test]
    fn group_pill_fits_widest_value() {
        // «Programma ▾» a 8 DIP per carattere ci sta con i margini.
        assert!(group_pill_w() >= "Programma ▾".chars().count() as f32 * 8.0);
        assert!(group_pill_w() >= pill_w_for("Utente OS ▾".chars().count()));
    }

    fn sample_session(sid: i64, user: &str, prog: &str, status: SessionStatus) -> SessionRow {
        SessionRow {
            key: SessionKey {
                inst_id: 1,
                sid,
                serial: 7,
                sql_id: "abc".into(),
                child_number: 0,
                plan_ref: String::new(),
            },
            username: user.into(),
            program: prog.into(),
            machine: "srv1".into(),
            osuser: "gio".into(),
            server: "DEDICATED".into(),
            status,
            status_raw: "ACTIVE".into(),
            blocking_sid: None,
            wait_event: String::new(),
            seconds_in_wait: 0,
            module: String::new(),
            logon_time: String::new(),
            sql_preview: "SELECT 1 FROM dual".into(),
        }
    }

    #[test]
    fn strip_and_adaptive_split_geometry() {
        let mut v = SqlSessionsView { visible: true, ..Default::default() };
        let panel = Rect::new(80.0, 30.0, 1100.0, 600.0);
        let s = v.strip(panel).unwrap();
        assert_eq!(s.w, DEFAULT_W);
        v.rect = Rect::new(s.x, s.y, 760.0, 600.0);
        // Largo >= 680 -> layout affiancato (Horizontal).
        let sp = v.split_rects();
        assert!(sp.horizontal && sp.detail.is_some());
        // Stretto < 680 -> layout impilato (Vertical).
        v.rect.w = 480.0;
        let sp2 = v.split_rects();
        assert!(!sp2.horizontal && sp2.detail.is_some());
        // Senza spazio per l'editor non mostra la colonna.
        assert!(v.strip(Rect::new(0.0, 0.0, 500.0, 400.0)).is_none());
    }

    #[test]
    fn group_collapse_and_selection_preserved() {
        let mut v = SqlSessionsView { visible: true, rect: Rect::new(0.0, 0.0, 720.0, 500.0), ..Default::default() };
        v.sessions_cache = vec![
            sample_session(10, "APP", "Toad.exe", SessionStatus::Active),
            sample_session(20, "HR", "sqlplus", SessionStatus::Inactive),
        ];
        v.rebuild_tree();
        // Ordine alfabetico case-insensitive dei gruppi: "sqlplus" precede "Toad.exe".
        assert_eq!(v.selected_key.as_ref().map(|k| k.sid), Some(20));
        // Seleziona SID 10 e verifica che resti selezionata anche comprimendo i gruppi o cambiando sql_id.
        v.selected_key = Some(v.sessions_cache[0].key.clone());
        v.sessions_cache[0].key.sql_id = "new_sql_id_99".into();
        assert!(matches!(v.menu_chosen(M_COLLAPSE_ALL), Action::None));
        assert_eq!(v.tree_rows.len(), 2);
        assert!(matches!(v.tree_rows[0], TreeRow::Group { expanded: false, .. }));
        assert_eq!(v.selected_key.as_ref().map(|k| (k.sid, k.sql_id.as_str())), Some((10, "new_sql_id_99")));
        assert!(matches!(v.menu_chosen(M_EXPAND_ALL), Action::None));
        assert_eq!(v.tree_rows.len(), 4);
        assert_eq!(v.selected_key.as_ref().map(|k| k.sid), Some(10));
    }
}
