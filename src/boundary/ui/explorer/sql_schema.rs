//! Explorer del database a destra dell'editor dei file `.sql`: albero espandibile schemi →
//! cartelle per tipo di risorsa (tabelle, viste, procedure, …) → voci → colonne (con il tipo) dal
//! catalogo della connessione scelta nella barra SQL.
//!
//! ```text
//! ┌ query.sql ──────────── Salva ✕ ┬ DATABASE · prod ── ⟳ ✕ ┐
//! │ ● prod ▾  ▶ Esegui …       [▥] │ ▾ dbo                   │  [▥] = mostra/nasconde
//! │ SELECT …                       │   ▾ T Tabelle      500+ │
//! │                                │       Filtro: ord    ✕  │
//! │                                │     ▾ T ordini          │
//! │                                │         id        int   │
//! │                                │       Carica altre…     │
//! │                                │   ▸ P Procedure         │
//! └────────────────────────────────┴─────────────────────────┘
//! ```
//!
//! Si legge solo ciò che si apre: all'inizio i nomi degli schemi, poi una cartella aperta, a pagine
//! (riga «Carica altre…» in fondo), e le colonne della tabella aperta, in background nel thread
//! della connessione (src/boundary/system/sql_catalog.rs), che sveglia la UI. Le tabelle si aprono
//! da sé, le altre cartelle con un click. Nel ramo aperto «lettura…», l'errore (click o riapertura
//! per riprovare) o che è vuoto. Una cartella si filtra per nome (riga in cima, scritta in linea
//! come la rinomina nell'albero dei file; Invio applica, Esc annulla): il filtro lo applica il
//! database. Qui solo stato dell'albero, disegno con `Draw` nei colori del tema e mouse. Click su
//! una riga: espande o chiude; doppio click: inserisce il nome nell'editor al cursore; tasto
//! destro: SELECT delle prime 100 righe nel dialetto (inserita o eseguita), definizione della voce,
//! nome, filtro, aggiorna il ramo o tutto. Bordo sinistro trascinabile.

use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::{PromptColors, Window};
use crate::boundary::system::sql::{self as runner, catalog};
use crate::boundary::ui::{es, structure, widgets};
use crate::boundary::ui::icons::{Icon, object_badge};
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::style;
use crate::entity::sql::{Auth, Engine, LimitStyle, SqlConfig, SqlConnection, password_attr};
use crate::entity::sql_catalog::{Branch, Catalog, More, Node, NodeKind, Note, ObjKind, nodes, open_unread, quote_ident, select_first};
use crate::entity::sql_objects::can_define;
use crate::entity::theme::Theme;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Larghezza iniziale e minima della colonna; spazio minimo lasciato all'editor.
pub const DEFAULT_W: f32 = 280.0;
pub const MIN_W: f32 = 170.0;
pub const MIN_EDITOR_W: f32 = 320.0;
/// Intestazione della colonna (come quella dell'editor).
const HEADER_H: f32 = style::SECTION_H;
/// Pulsante «mostra/nascondi» nella barra SQL.
const TOGGLE_W: f32 = 30.0;
/// Spazio tra i due pulsanti laterali della barra SQL (e tra questi e gli altri pulsanti).
const BAR_GAP: f32 = 6.0;
/// Righe per la SELECT del menu.
pub const FIRST_ROWS: u32 = 100;
/// Id delle voci del menu contestuale (sopra quelli della barra SQL).
pub const MENU_BASE: u32 = 60_000;
const M_INSERT_SELECT: u32 = MENU_BASE + 1;
const M_RUN_SELECT: u32 = MENU_BASE + 2;
const M_INSERT_NAME: u32 = MENU_BASE + 3;
const M_COPY_NAME: u32 = MENU_BASE + 4;
const M_REFRESH: u32 = MENU_BASE + 5;
const M_REFRESH_BRANCH: u32 = MENU_BASE + 6;
const M_COPY_ERROR: u32 = MENU_BASE + 7;
const M_INSERT_DEF: u32 = MENU_BASE + 8;
const M_FILTER: u32 = MENU_BASE + 9;
const M_CLEAR_FILTER: u32 = MENU_BASE + 10;

fn row_h() -> f32 {
    es(style::ROW_H)
}

/// Cosa deve fare l'explorer dopo un evento della colonna.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    None,
    /// Inserire il testo nell'editor al cursore.
    Insert(String),
    /// Aggiungere l'istruzione in fondo al file ed eseguirla.
    Run(String),
    /// Rileggere gli schemi (può chiedere la password).
    Refresh,
    /// Inizia il trascinamento del bordo: catturare il mouse.
    Capture,
    /// Leggere (o rileggere) questo ramo: aperto e non ancora letto, pagina successiva, filtro
    /// cambiato, o «Aggiorna» dal suo menu.
    Open(Branch),
    /// Chiedere la definizione di una voce ([`Branch::Definition`]) e inserirla nell'editor quando arriva.
    Definition(Branch),
    /// Si scrive il filtro di una cartella: la tastiera va all'explorer.
    Focus,
}

/// Filtro di una cartella in scrittura.
#[derive(Clone, Debug, PartialEq)]
struct FilterEdit {
    schema: String,
    kind: ObjKind,
    text: String,
}

pub struct SchemaView {
    /// Colonna mostrata (pulsante nella barra SQL).
    pub visible: bool,
    /// Larghezza voluta (DIP); quella reale la limita lo spazio dell'editor.
    pub width: f32,
    /// Righe espanse di ogni connessione: cambiandola non si aprono (né si leggono) rami omonimi.
    /// Per le cartelle che si aprono da sé la chiave vuol dire «chiusa».
    expanded: HashMap<String, HashSet<String>>,
    /// Cambia a ogni espansione: le righe si ricalcolano solo allora.
    version: u64,
    /// Prima riga mostrata.
    scroll: usize,
    /// Riga selezionata (chiave o indice nella lista corrente).
    sel: Option<usize>,
    /// Righe dell'ultimo disegno con il catalogo e la versione da cui vengono.
    rows: Vec<Node>,
    cat: Option<Arc<Catalog>>,
    built: (usize, u64),
    /// Area della colonna all'ultimo disegno.
    rect: Rect,
    /// Trascinamento del bordo sinistro: x del click e larghezza in quel momento.
    drag: Option<(f32, f32)>,
    /// Connessioni per cui il caricamento automatico è già partito.
    auto: HashSet<String>,
    /// Connessioni già preparate (Oracle: connessione aperta in anticipo).
    prepared: HashSet<String>,
    /// Connessione delle righe calcolate (cambiandola si torna in cima).
    built_conn: String,
    /// Errore dell'ultima richiesta (prima che arrivi al thread).
    pub note: Option<String>,
    /// Riga sotto il menu contestuale.
    menu_row: Option<Node>,
    /// Dialetto della connessione (virgolette e limite) all'ultimo disegno.
    quote: (char, char),
    limit: LimitStyle,
    /// Filtro in scrittura (riga in linea in cima alla sua cartella).
    filter_edit: Option<FilterEdit>,
}

impl Default for SchemaView {
    fn default() -> Self {
        Self {
            visible: true,
            width: DEFAULT_W,
            expanded: HashMap::new(),
            version: 0,
            scroll: 0,
            sel: None,
            rows: Vec::new(),
            cat: None,
            built: (0, u64::MAX),
            rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            drag: None,
            auto: HashSet::new(),
            prepared: HashSet::new(),
            built_conn: String::new(),
            note: None,
            menu_row: None,
            quote: ('"', '"'),
            limit: LimitStyle::Limit,
            filter_edit: None,
        }
    }
}

/// Stringa di connessione per aprire `conn` se non è già aperta (`Ok(None)` se lo è), con la
/// password dalla Gestione credenziali o chiesta con `ask` (come l'esecuzione delle query).
/// `Err` vuoto = password non data.
pub fn connect_string(conn: &SqlConnection, ask: Option<(Window, &Theme)>) -> Result<Option<String>, String> {
    let name = conn.name.trim();
    if runner::is_open(name) {
        return Ok(None);
    }
    let ask = || {
        let (w, t) = ask?;
        let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
        let label = fill("Password di «{}» per la connessione «{}»", &[conn.user.trim(), name]);
        w.prompt_secret("SQL", &label, colors)
    };
    match runner::connect_string(conn, ask) {
        Ok(cs) => Ok(Some(cs)),
        Err(runner::NoConnect::NoPassword) => Err(String::new()),
        Err(e) => Err(e.message().into()),
    }
}

/// Stringa di connessione per aprire il monitor sessioni di `conn` se non è già aperto
/// (`Ok(None)` se lo è), con la password dalla Gestione credenziali o chiesta con `ask`.
/// `Err` vuoto = password non data.
pub fn monitor_connect_string(conn: &SqlConnection, ask: Option<(Window, &Theme)>) -> Result<Option<String>, String> {
    let name = conn.name.trim();
    if crate::boundary::system::sql::sessions::is_open(name) {
        return Ok(None);
    }
    let mut cs = conn.connection_string();
    if cs.is_empty() {
        return Err(tr("La connessione non ha né un driver né un DSN: completala nelle impostazioni (scheda SQL).").into());
    }
    if conn.needs_password() {
        let saved = crate::boundary::platform::secrets::get(&runner::secret_key(name));
        let pwd = saved.or_else(|| {
            let (w, t) = ask?;
            let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
            let label = fill("Password di «{}» per la connessione «{}»", &[conn.user.trim(), name]);
            w.prompt_secret("SQL", &label, colors)
        });
        let Some(pwd) = pwd else { return Err(String::new()) };
        cs.push(';');
        cs.push_str(&password_attr(&pwd));
    }
    Ok(Some(cs))
}

/// Il monitor sessioni può aprirsi senza chiedere nulla all'utente (password già in Gestione
/// credenziali o non richiesta).
pub fn monitor_quiet(conn: &SqlConnection) -> bool {
    let name = conn.name.trim();
    crate::boundary::system::sql::sessions::is_open(name)
        || conn.auth == Auth::None
        || (conn.auth == Auth::Integrated && conn.engine() == Engine::SqlServer)
        || (conn.needs_password() && crate::boundary::platform::secrets::get(&runner::secret_key(name)).is_some())
}

/// Chiede i rami `branches` di `conn` se si può fare senza chiedere nulla all'utente ([`quiet`]):
/// false se no.
pub fn load_quiet(conn: &SqlConnection, branches: Vec<Branch>) -> bool {
    let ok = quiet(conn);
    if ok {
        branches.into_iter().for_each(|b| SchemaView::load(conn, b, None));
    }
    ok
}

/// Si può leggere il catalogo senza chiedere nulla all'utente (né password né login nel
/// browser): connessione già aperta, SQLite incorporato, nessuna autenticazione o quella
/// integrata di Windows per SQL Server.
fn quiet(conn: &SqlConnection) -> bool {
    runner::is_open(conn.name.trim())
        || conn.sqlite_file().is_some()
        || conn.auth == Auth::None
        || (conn.auth == Auth::Integrated && conn.engine() == Engine::SqlServer)
}

impl SchemaView {
    /// Colonna dentro il pannello dell'editor `panel` (a destra), se mostrata e se c'è spazio.
    pub fn strip(&self, panel: Rect) -> Option<Rect> {
        if !self.visible || panel.w < MIN_W + MIN_EDITOR_W {
            return None;
        }
        let w = self.width.clamp(MIN_W, panel.w - MIN_EDITOR_W).round();
        Some(Rect::new(panel.x + panel.w - w, panel.y, w, panel.h))
    }

    /// Pulsante «mostra/nascondi risorse del database» in fondo a destra della barra SQL `bar`
    /// (accanto a [`Self::sessions_toggle_rect`]).
    pub fn toggle_rect(bar: Rect) -> Rect {
        Rect::new(bar.x + bar.w - 2.0 * TOGGLE_W - BAR_GAP - 6.0, bar.y + 4.0, TOGGLE_W, bar.h - 8.0)
    }

    /// Pulsante «mostra/nascondi analisi delle sessioni» all'estremità destra della barra SQL `bar`.
    pub fn sessions_toggle_rect(bar: Rect) -> Rect {
        Rect::new(bar.x + bar.w - TOGGLE_W - 6.0, bar.y + 4.0, TOGGLE_W, bar.h - 8.0)
    }

    /// Barra SQL senza lo spazio dei due pulsanti laterali (la disegna e la gestisce `sql_panel`).
    pub fn bar_rest(bar: Rect) -> Rect {
        Rect::new(bar.x, bar.y, (bar.w - 2.0 * TOGGLE_W - BAR_GAP - 10.0).max(0.0), bar.h)
    }

    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        self.drag = None;
        self.cancel_filter();
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.drag = None;
        self.cancel_filter();
    }

    fn header(&self) -> Rect {
        Rect::new(self.rect.x, self.rect.y, self.rect.w, HEADER_H)
    }

    fn list(&self) -> Rect {
        let r = self.rect;
        Rect::new(r.x, r.y + HEADER_H, r.w, (r.h - HEADER_H).max(0.0))
    }

    fn refresh_btn(&self) -> Rect {
        let h = self.header();
        Rect::new(h.x + h.w - 54.0, h.y + (h.h - 22.0) / 2.0, 24.0, 22.0)
    }

    fn close_btn(&self) -> Rect {
        let h = self.header();
        Rect::new(h.x + h.w - 30.0, h.y + (h.h - 22.0) / 2.0, 24.0, 22.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.w > 0.0 && (self.rect.contains(x, y) || self.over_edge(x, y))
    }

    /// Il punto è sul bordo sinistro trascinabile.
    pub fn over_edge(&self, x: f32, y: f32) -> bool {
        let r = self.rect;
        r.w > 0.0 && y >= r.y && y < r.y + r.h && (x - r.x).abs() <= 3.0
    }

    fn visible_rows(&self) -> usize {
        (self.list().h / row_h()).floor().max(1.0) as usize
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let l = self.list();
        if !l.contains(x, y) {
            return None;
        }
        let i = self.scroll + ((y - l.y) / row_h()).floor() as usize;
        (i < self.rows.len()).then_some(i)
    }

    /// Rettangolo della riga `i` (anche fuori vista).
    fn row_rect(&self, i: usize) -> Rect {
        let l = self.list();
        Rect::new(l.x, l.y + (i as f32 - self.scroll as f32) * row_h(), l.w, row_h())
    }

    /// «✕» a destra della riga del filtro: lo toglie.
    fn clear_filter_btn(&self, i: usize) -> Rect {
        let r = self.row_rect(i);
        Rect::new(r.x + r.w - 26.0, r.y, 22.0, r.h)
    }

    /// Nome di una riga come va scritto nella query: schema, voce qualificata o colonna; `None`
    /// per cartelle, avvisi, filtro e «Carica altre…».
    fn name_of(&self, n: &Node) -> Option<String> {
        let cat = self.cat.as_ref()?;
        match n.kind {
            NodeKind::Schema => Some(quote_ident(&cat.schemas.get(n.schema)?.name, self.quote)),
            NodeKind::Object(_) => cat.obj_of(n).map(|(s, o)| cat.qualified(&s.name, &o.name, self.quote)),
            NodeKind::Column => {
                let (s, o) = cat.obj_of(n)?;
                s.columns_of(&o.name).ready()?.get(n.column).map(|c| quote_ident(&c.name, self.quote))
            }
            _ => None,
        }
    }

    /// Espande o chiude la riga `i`. Espandendo un ramo non ancora letto (o fallito) lo restituisce:
    /// va chiesto (per uno schema, le sue tabelle).
    fn toggle_row(&mut self, i: usize) -> Option<Branch> {
        let n = self.rows.get(i)?.clone();
        if !n.has_children || n.key.is_empty() {
            return None;
        }
        let open = self.expanded.entry(self.built_conn.clone()).or_default();
        self.version += 1;
        if !open.remove(&n.key) {
            open.insert(n.key.clone());
        }
        if n.expanded {
            return None;
        }
        let cat = self.cat.as_ref()?;
        match n.kind {
            NodeKind::Schema => {
                // Le tabelle si aprono da sé con lo schema.
                let s = cat.schemas.get(n.schema)?;
                let f = s.folders.iter().find(|f| f.kind.open_by_default() && f.items.ready().is_none())?;
                let closed = self.expanded.get(&self.built_conn).is_some_and(|o| o.contains(&crate::entity::sql_catalog::folder_key(&s.name, f.kind)));
                (!closed).then(|| Branch::first(&s.name, f.kind, &f.filter))
            }
            NodeKind::Folder(_) => cat.folder_of(&n)?.1.items.ready().is_none().then(|| cat.branch(&n)).flatten(),
            _ => {
                let (s, o) = cat.obj_of(&n)?;
                s.columns_of(&o.name).ready().is_none().then(|| cat.branch(&n)).flatten()
            }
        }
    }

    // ---------- filtro ----------

    /// Si sta scrivendo il filtro di una cartella (la tastiera va qui).
    pub fn filtering(&self) -> bool {
        self.filter_edit.is_some()
    }

    /// Inizia a scrivere il filtro della cartella della riga `n` (aprendola se è chiusa).
    fn start_filter(&mut self, n: &Node) -> Action {
        let Some(cat) = self.cat.clone() else { return Action::None };
        let Some((s, f)) = cat.folder_of(n) else { return Action::None };
        if let Some(i) = self.rows.iter().position(|r| r.kind == NodeKind::Folder(f.kind) && r.schema == n.schema && !r.expanded) {
            self.toggle_row(i);
        }
        self.filter_edit = Some(FilterEdit { schema: s.name.clone(), kind: f.kind, text: f.filter.clone() });
        self.version += 1;
        Action::Focus
    }

    pub fn cancel_filter(&mut self) {
        if self.filter_edit.take().is_some() {
            self.version += 1;
        }
    }

    /// Tasto mentre si scrive il filtro: Invio applica (la cartella si rilegge dalla prima pagina),
    /// Esc annulla, Backspace cancella. `None` = il carattere arriverà con [`SchemaView::filter_char`].
    pub fn filter_key(&mut self, vk: u16) -> Option<Action> {
        let f = self.filter_edit.as_mut()?;
        match vk {
            0x0D => {
                let f = self.filter_edit.take()?;
                self.version += 1;
                Some(Action::Open(Branch::first(&f.schema, f.kind, f.text.trim())))
            }
            0x1B => {
                self.cancel_filter();
                Some(Action::None)
            }
            0x08 => {
                f.text.pop();
                self.version += 1;
                Some(Action::None)
            }
            // Frecce, Home, Fine, Canc: niente da fare in un campo così semplice.
            0x23..=0x28 | 0x2E => Some(Action::None),
            _ => None,
        }
    }

    /// Carattere scritto nel filtro.
    pub fn filter_char(&mut self, c: char) {
        if let Some(f) = self.filter_edit.as_mut()
            && !c.is_control()
        {
            f.text.push(c);
            self.version += 1;
        }
    }

    // ---------- mouse ----------

    /// Click sinistro dentro la colonna.
    pub fn mouse_down(&mut self, x: f32, y: f32) -> Action {
        let row = self.row_at(x, y);
        if self.filter_edit.is_some() && row.and_then(|i| self.rows.get(i)).is_none_or(|n| n.kind != NodeKind::Filter) {
            self.cancel_filter();
        }
        if self.over_edge(x, y) {
            self.drag = Some((x, self.rect.w));
            return Action::Capture;
        }
        if self.close_btn().contains(x, y) {
            self.toggle();
            return Action::None;
        }
        if self.refresh_btn().contains(x, y) {
            return Action::Refresh;
        }
        let Some(i) = row else { return Action::None };
        self.sel = Some(i);
        let n = self.rows[i].clone();
        let Some(cat) = self.cat.clone() else { return Action::None };
        match &n.kind {
            // Click sull'errore di un ramo: si riprova.
            NodeKind::Note { note: Note::Failed(_), .. } => cat.branch(&n).map_or(Action::None, Action::Open),
            // Pagina successiva (o di nuovo, se non era riuscita).
            NodeKind::More => {
                let busy = cat.folder_of(&n).is_some_and(|(_, f)| f.more == More::Loading);
                if busy { Action::None } else { cat.branch(&n).map_or(Action::None, Action::Open) }
            }
            NodeKind::Filter if self.filter_edit.is_none() && self.clear_filter_btn(i).contains(x, y) => {
                cat.folder_of(&n).map_or(Action::None, |(s, f)| Action::Open(Branch::first(&s.name, f.kind, "")))
            }
            NodeKind::Filter if self.filter_edit.is_none() => self.start_filter(&n),
            NodeKind::Filter => Action::Focus,
            _ => self.toggle_row(i).map_or(Action::None, Action::Open),
        }
    }

    /// Doppio click: il nome della riga va nell'editor (il primo click aveva espanso o chiuso la
    /// riga: si torna com'era).
    pub fn double_click(&mut self, x: f32, y: f32) -> Action {
        let Some(i) = self.row_at(x, y) else { return Action::None };
        let Some(n) = self.rows.get(i).cloned() else { return Action::None };
        if !matches!(n.kind, NodeKind::Object(_) | NodeKind::Column) {
            return Action::None;
        }
        self.toggle_row(i);
        self.name_of(&n).map_or(Action::None, Action::Insert)
    }

    /// Menu contestuale della riga sotto il punto; `None` fuori.
    pub fn context_menu(&mut self, x: f32, y: f32) -> Option<Menu> {
        if !self.list().contains(x, y) {
            return None;
        }
        let row = self.row_at(x, y).and_then(|i| self.rows.get(i).cloned());
        self.sel = self.row_at(x, y);
        self.menu_row = row.clone();
        let mut items = Vec::new();
        let sep = |items: &mut Vec<MenuItem>| {
            if items.last().is_some_and(|i: &MenuItem| !i.separator) {
                items.push(MenuItem::separator());
            }
        };
        if let (Some(n), Some(cat)) = (&row, self.cat.clone()) {
            if let NodeKind::Object(kind) = n.kind {
                if kind.has_columns() {
                    let short = match self.limit {
                        LimitStyle::Top => "TOP 100",
                        LimitStyle::Limit => "LIMIT 100",
                        LimitStyle::FetchFirst => "FETCH FIRST 100",
                    };
                    items.push(MenuItem::new(M_RUN_SELECT, "Esegui SELECT delle prime 100 righe").shortcut(short));
                    items.push(MenuItem::new(M_INSERT_SELECT, "Inserisci SELECT delle prime 100 righe").shortcut(short));
                }
                if can_define(cat.engine, kind) {
                    items.push(MenuItem::new(M_INSERT_DEF, "Inserisci la definizione nell'editor"));
                }
                sep(&mut items);
            }
            match &n.kind {
                NodeKind::Note { note: Note::Failed(_), .. } => items.push(MenuItem::new(M_COPY_ERROR, "Copia l'errore")),
                NodeKind::More if matches!(cat.folder_of(n), Some((_, f)) if matches!(f.more, More::Failed(_))) => items.push(MenuItem::new(M_COPY_ERROR, "Copia l'errore")),
                NodeKind::Schema | NodeKind::Object(_) | NodeKind::Column => {
                    if n.kind != NodeKind::Schema {
                        items.push(MenuItem::new(M_INSERT_NAME, "Inserisci il nome nell'editor"));
                    }
                    items.push(MenuItem::new(M_COPY_NAME, "Copia il nome"));
                }
                _ => {}
            }
            sep(&mut items);
            // Filtro della cartella della riga (cartella, voce, filtro, avviso, «Carica altre…»).
            let in_folder = !matches!(n.kind, NodeKind::Schema | NodeKind::Column | NodeKind::Note { in_table: true, .. });
            if let Some((_, f)) = cat.folder_of(n).filter(|_| in_folder) {
                items.push(MenuItem::new(M_FILTER, "Filtra per nome…"));
                if !f.filter.is_empty() {
                    items.push(MenuItem::new(M_CLEAR_FILTER, "Togli il filtro"));
                }
                sep(&mut items);
            }
            // Solo il ramo della riga: una cartella o le colonne di una tabella.
            match cat.branch(n) {
                Some(Branch::Objects { kind, .. }) => items.push(MenuItem::new(M_REFRESH_BRANCH, &fill("Aggiorna «{}»", &[tr(kind.label())]))),
                Some(Branch::Columns { table, .. }) => items.push(MenuItem::new(M_REFRESH_BRANCH, &fill("Aggiorna «{}»", &[&table]))),
                _ => {}
            }
        }
        items.push(MenuItem::new(M_REFRESH, "Aggiorna il catalogo"));
        Some(Menu { items })
    }

    /// Voce scelta nel menu contestuale.
    pub fn menu_chosen(&mut self, id: u32) -> Action {
        if id == M_REFRESH {
            return Action::Refresh;
        }
        let Some(n) = self.menu_row.take() else { return Action::None };
        let Some(cat) = self.cat.clone() else { return Action::None };
        match id {
            // «Aggiorna» su «Carica altre…» rilegge la cartella da capo.
            M_REFRESH_BRANCH => match cat.branch(&n) {
                Some(Branch::Objects { schema, kind, filter, .. }) => return Action::Open(Branch::first(&schema, kind, &filter)),
                b => return b.map_or(Action::None, Action::Open),
            },
            M_COPY_ERROR => {
                let e = match &n.kind {
                    NodeKind::Note { note: Note::Failed(e), .. } => Some(e.clone()),
                    NodeKind::More => cat.folder_of(&n).and_then(|(_, f)| if let More::Failed(e) = &f.more { Some(e.clone()) } else { None }),
                    _ => None,
                };
                if let Some(e) = e {
                    clipboard::set_text(&e);
                }
                return Action::None;
            }
            M_FILTER => return self.start_filter(&n),
            M_CLEAR_FILTER => return cat.folder_of(&n).map_or(Action::None, |(s, f)| Action::Open(Branch::first(&s.name, f.kind, ""))),
            M_INSERT_DEF => {
                return cat.obj_of(&n).map_or(Action::None, |(s, o)| Action::Definition(Branch::Definition { schema: s.name.clone(), kind: o.kind, name: o.name.clone() }));
            }
            _ => {}
        }
        let Some(name) = self.name_of(&n) else { return Action::None };
        match id {
            M_INSERT_SELECT => Action::Insert(select_first(self.limit, &name, FIRST_ROWS)),
            M_RUN_SELECT => Action::Run(select_first(self.limit, &name, FIRST_ROWS)),
            M_INSERT_NAME => Action::Insert(name),
            M_COPY_NAME => {
                clipboard::set_text(&name);
                Action::None
            }
            _ => Action::None,
        }
    }

    /// Trascinamento del bordo sinistro: la colonna si allarga andando a sinistra.
    pub fn drag_to(&mut self, x: f32) {
        if let Some((x0, w0)) = self.drag {
            self.width = (w0 - (x - x0)).max(MIN_W);
        }
    }

    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    pub fn wheel(&mut self, delta: i32) {
        let rows = self.visible_rows();
        let n = self.rows.len();
        let d = -(delta as isize) / 40;
        self.scroll = (self.scroll as isize + d).clamp(0, n.saturating_sub(rows) as isize) as usize;
    }

    pub fn hover_key(&self, x: f32, y: f32) -> u32 {
        if self.over_edge(x, y) {
            return 1;
        }
        if self.refresh_btn().contains(x, y) {
            return 2;
        }
        if self.close_btn().contains(x, y) {
            return 3;
        }
        self.row_at(x, y).map_or(0, |i| 10 + i as u32)
    }

    /// Il punto è su qualcosa di cliccabile (cursore a mano).
    pub fn clickable(&self, x: f32, y: f32) -> bool {
        self.refresh_btn().contains(x, y) || self.close_btn().contains(x, y) || self.row_at(x, y).is_some()
    }

    pub fn tooltip_at(&self, x: f32, y: f32) -> Option<(Rect, Cow<'static, str>)> {
        let r = self.refresh_btn();
        if r.contains(x, y) {
            return Some((r, tr("Rileggi gli schemi e i rami aperti").into()));
        }
        let c = self.close_btn();
        if c.contains(x, y) {
            return Some((c, tr("Nascondi l'explorer del database").into()));
        }
        let i = self.row_at(x, y)?;
        let n = &self.rows[i];
        let text: Cow<'static, str> = match &n.kind {
            // L'errore di un ramo di solito non ci sta in una riga: intero nel suggerimento.
            NodeKind::Note { note: Note::Failed(e), .. } => e.clone().into(),
            NodeKind::More => match self.cat.as_ref().and_then(|c| c.folder_of(n)).map(|(_, f)| &f.more) {
                Some(More::Failed(e)) => e.clone().into(),
                _ => return None,
            },
            NodeKind::Filter if self.filter_edit.is_some() => tr("Invio applica il filtro (lo applica il database), Esc annulla").into(),
            NodeKind::Filter if self.clear_filter_btn(i).contains(x, y) => tr("Togli il filtro").into(),
            NodeKind::Filter => tr("Clic per cambiare il filtro").into(),
            _ => return None,
        };
        Some((self.row_rect(i), text))
    }

    // ---------- caricamento ----------

    /// Lettura automatica del catalogo della connessione `name` quando non serve chiedere nulla
    /// (una volta per connessione: dopo, solo con ⟳ o dopo che una query l'ha aperta).
    pub fn autoload(&mut self, name: &str, cfg: &SqlConfig) {
        if !self.visible || catalog::state(name).is_some() {
            return;
        }
        let Some(conn) = cfg.find(name) else { return };
        let open = runner::is_open(name);
        if !(quiet(conn)) || (!open && self.auto.contains(name)) {
            return;
        }
        self.auto.insert(name.to_string());
        self.request(conn, None);
    }

    /// Prepara una volta la connessione `name` scelta nella barra SQL, se è Oracle (login
    /// lento): con la password già salvata (o senza password) la apre subito in background.
    pub fn prepare(&mut self, name: &str, cfg: &SqlConfig) {
        if self.prepared.contains(name) {
            return;
        }
        self.prepared.insert(name.to_string());
        let Some(conn) = cfg.find(name) else { return };
        if !conn.oracle_native() || conn.server.trim().is_empty() {
            return;
        }
        if let Ok(Some(cs)) = connect_string(conn, None)
            && let Err(e) = runner::preconnect(name, cs)
        {
            self.note = Some(e);
        }
    }

    /// Chiede il ramo `branch` di `conn`, aprendo la connessione se serve (con `ask` può chiedere la
    /// password). Se non si può, il motivo va sul ramo.
    pub fn load(conn: &SqlConnection, branch: Branch, ask: Option<(Window, &Theme)>) {
        let name = conn.name.trim();
        match connect_string(conn, ask) {
            Ok(cs) => catalog::request_branch(name, cs, branch),
            Err(e) if e.is_empty() => catalog::fail_branch(name, branch, tr("connessione non aperta")),
            Err(e) => catalog::fail_branch(name, branch, &e),
        }
    }

    /// Chiede gli schemi di `conn` (con `ask` può chiedere la password).
    pub fn request(&mut self, conn: &SqlConnection, ask: Option<(Window, &Theme)>) {
        self.note = None;
        let name = conn.name.trim();
        match connect_string(conn, ask).and_then(|cs| catalog::request(name, cs)) {
            Ok(()) => {}
            Err(e) if e.is_empty() => {}
            Err(e) => self.note = Some(e),
        }
    }

    // ---------- disegno ----------

    /// Disegna la colonna in `r` per la connessione `conn` della barra SQL.
    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, conn: Option<&SqlConnection>, hover: Option<(f32, f32)>) {
        self.rect = r;
        let conn_name = conn.map(|c| c.name.trim().to_string()).unwrap_or_default();
        if conn_name != self.built_conn {
            self.cancel_filter();
        }
        let ready = |st: Option<catalog::State>| match st {
            Some(catalog::State::Ready(c)) => Some(c),
            _ => None,
        };
        let mut state = conn.and_then(|_| catalog::state(&conn_name));
        if let Some(c) = conn {
            self.quote = c.profile().quote;
            self.limit = c.profile().limit;
        }
        let none = HashSet::new();
        let open = self.expanded.get(&conn_name).unwrap_or(&none);
        let mut cat = ready(state.clone());
        let same = |cat: &Option<Arc<Catalog>>| conn_name == self.built_conn && (cat.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize), self.version) == self.built;
        if let (Some(conn), Some(c), false) = (conn, &cat, same(&cat)) {
            // Rami aperti e mai letti (tabelle che si aprono da sé, rami rimasti espansi dopo
            // «Aggiorna»): si leggono senza un click, ma senza aprire finestre per la password.
            let unread = open_unread(c, &|k| open.contains(k));
            if !unread.is_empty() {
                if !load_quiet(conn, unread.clone()) {
                    unread.into_iter().for_each(|b| catalog::fail_branch(&conn_name, b, tr("connessione non aperta")));
                }
                state = catalog::state(&conn_name);
                cat = ready(state.clone());
            }
        }
        // Righe dal catalogo, ricalcolate solo se cambia il catalogo, un'espansione o il filtro in
        // scrittura.
        if !same(&cat) {
            // Altra connessione: si torna in cima. Lo stesso catalogo con un ramo in più (o in meno)
            // lascia la posizione e la riga selezionata.
            let keep = conn_name == self.built_conn && cat.is_some();
            let sel = self.sel.and_then(|i| self.rows.get(i)).map(|n| n.key.clone()).filter(|k| !k.is_empty());
            let editing = self.filter_edit.as_ref().map(|f| (f.schema.as_str(), f.kind));
            let rows = cat.as_ref().map(|c| nodes(c, &|k| open.contains(k), editing)).unwrap_or_default();
            if !keep {
                self.sel = None;
                self.scroll = 0;
            } else if let Some(i) = sel.and_then(|k| rows.iter().position(|n| n.key == k)) {
                self.sel = Some(i);
            }
            self.rows = rows;
            self.built = (cat.as_ref().map_or(0, |c| Arc::as_ptr(c) as usize), self.version);
            self.built_conn = conn_name;
        }
        self.cat = cat;
        let hover = hover.filter(|&(x, y)| r.contains(x, y) && self.drag.is_none());
        let o = widgets::tones(t);
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        let edge_hot = self.drag.is_some() || hover.is_some_and(|(x, y)| self.over_edge(x, y));
        d.fill(r.x, r.y, if edge_hot { 3.0 } else { 1.0 }, r.h, hex(if edge_hot { t.accent } else { o.border }));

        // Intestazione: etichetta di sezione (Semibold 11, senza maiuscolo) col nome della
        // connessione com'è, ⟳ e ✕ coi controlli condivisi.
        let h = self.header();
        let title = match conn {
            Some(c) => format!("{} · {}", tr("DATABASE"), c.name.trim()),
            None => tr("DATABASE").to_string(),
        };
        let rb = self.refresh_btn();
        let cb = self.close_btn();
        let hot = |b: Rect| hover.is_some_and(|(x, y)| b.contains(x, y));
        // Icona del motore prima del titolo (solo con una connessione scelta).
        let mut tx = h.x + 12.0;
        if let Some(c) = conn {
            let side = es(16.0);
            Icon::Sql(c.engine()).draw(d, t, tx, h.y + (h.h - side) / 2.0, side, 1.0);
            tx += side + es(6.0);
        }
        structure::section_label(d, t, &title, tx, h.y, (rb.x - tx - 4.0).max(0.0), h.h, crate::boundary::ui::explorer_scale());
        widgets::close_button(d, t, cb, hot(cb));
        // Aggiorna acceso mentre gli schemi si rileggono (l'albero di prima resta a vista).
        let busy = catalog::refreshing(&self.built_conn);
        let c = hex(if busy { t.accent } else if hot(rb) { t.fg } else { t.muted });
        widgets::icon_button(d, t, rb, crate::entity::style::glyph::SYNC, crate::entity::style::glyph::Size::Column, crate::entity::style::glyph::Zone::Chrome, hot(rb), c);

        let l = self.list();
        d.push_clip(l.x, l.y, l.w, l.h);
        let msg: Option<(String, bool)> = match (&state, conn) {
            (_, None) => Some((tr("Scegli una connessione nella barra SQL.").into(), false)),
            _ if self.note.is_some() => self.note.clone().map(|n| (n, true)),
            (None, Some(_)) => Some((tr("Premi ⟳ per esplorare il database (si apre la connessione).").into(), false)),
            (Some(catalog::State::Loading), _) => Some((tr("Lettura degli schemi…").into(), false)),
            (Some(catalog::State::Failed(e)), _) => Some((e.clone(), true)),
            (Some(catalog::State::Ready(c)), _) if c.schemas.is_empty() => Some((tr("Nessuno schema.").into(), false)),
            _ => None,
        };
        if let Some((text, err)) = msg {
            // Testo a capo a mano: righe del messaggio, al più quante ne stanno.
            let mut y = l.y + es(6.0);
            for line in wrap(d, &text, l.w - 24.0).into_iter().take(12) {
                d.etext(&line, l.x + 12.0, y, l.w - 20.0, es(20.0), hex(if err { t.err } else { crate::entity::style::secondary(t) }));
                y += es(18.0);
            }
            d.pop_clip();
            d.pop_clip();
            return;
        }
        let rows = self.visible_rows();
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(rows));
        let hovered = hover.and_then(|(x, y)| self.row_at(x, y));
        let Some(cat) = self.cat.clone() else {
            d.pop_clip();
            d.pop_clip();
            return;
        };
        for (i, n) in self.rows.iter().enumerate().skip(self.scroll).take(rows + 1) {
            let y = l.y + (i - self.scroll) as f32 * row_h();
            // Righe arrotondate rientrate di 4 come l'albero dei file (structure.rs).
            structure::row_hover(d, t, l.x, l.w, y, row_h(), hovered == Some(i) && self.sel != Some(i));
            if self.sel == Some(i) {
                structure::row_selected(d, t, l.x, l.w, y, row_h(), true);
            }
            let indent = n.depth as f32 * es(style::TREE_INDENT);
            let tx = structure::column_text_x(l.x) + indent;
            if n.has_children {
                structure::column_arrow(d, t, l.x, indent, y, row_h(), n.expanded);
            }
            let s = &cat.schemas[n.schema];
            let right = l.x + l.w - 8.0;
            let ty = structure::row_text_y(y, row_h());
            let folder = s.folders.get(n.folder);
            match &n.kind {
                NodeKind::Schema => {
                    let label = if s.name.is_empty() { tr("(senza schema)").to_string() } else { s.name.clone() };
                    d.etext(&label, tx, ty, (right - tx).max(0.0), row_h(), hex(t.fg));
                }
                NodeKind::Folder(kind) => {
                    let Some(f) = folder else { continue };
                    let bw = object_badge(d, t, *kind, tx, y, row_h(), 0.7);
                    // Quante voci sono lette (`+` se ce ne sono altre), una volta lette.
                    let count = f.items.ready().map(|v| format!("{}{}", v.len(), if f.more == More::No { "" } else { "+" })).unwrap_or_default();
                    let cw = if count.is_empty() { 0.0 } else { d.r.etext_width(&count) };
                    let nx = tx + bw + 6.0;
                    d.etext(tr(kind.label()), nx, ty, (right - cw - 8.0 - nx).max(0.0), row_h(), hex(t.fg));
                    if !count.is_empty() {
                        d.etext(&count, right - cw, ty, cw + 4.0, row_h(), hex(crate::entity::style::secondary(t)));
                    }
                }
                NodeKind::Object(kind) => {
                    let Some(o) = folder.and_then(|f| f.items.ready()?.get(n.item)) else { continue };
                    // Voci senza colonne non hanno la freccia: il badge prende il suo posto.
                    let bx = if n.has_children { tx } else { l.x + style::COLUMN_PAD_X + indent };
                    let bw = object_badge(d, t, *kind, bx, y, row_h(), 1.0);
                    let nx = bx + bw + 6.0;
                    let pw = if o.parent.is_empty() { 0.0 } else { d.r.etext_width(&o.parent).min(l.w * 0.4) };
                    d.etext(&o.name, nx, ty, (right - pw - 8.0 - nx).max(0.0), row_h(), hex(t.fg));
                    if pw > 0.0 {
                        d.etext(&o.parent, right - pw, ty, pw + 2.0, row_h(), hex(crate::entity::style::secondary(t)));
                    }
                }
                NodeKind::Column => {
                    let Some(c) = folder.and_then(|f| f.items.ready()?.get(n.item)).and_then(|o| s.columns_of(&o.name).ready()?.get(n.column)) else { continue };
                    let tw = d.r.etext_width(&c.type_name).min(l.w * 0.45);
                    let name_w = (right - tw - 8.0 - tx).max(0.0);
                    d.etext(&c.name, tx, ty, name_w, row_h(), hex(t.fg).with_alpha(0.85));
                    d.etext(&c.type_name, right - tw, ty, tw + 2.0, row_h(), hex(crate::entity::style::secondary(t)));
                }
                NodeKind::Filter => {
                    let editing = self.filter_edit.as_ref().filter(|e| folder.is_some_and(|f| f.kind == e.kind) && e.schema == s.name);
                    let label = tr("Filtro:");
                    let lw = d.r.etext_width(label);
                    d.etext(label, tx, ty, lw + 4.0, row_h(), hex(crate::entity::style::secondary(t)));
                    let fx = tx + lw + 6.0;
                    let fw = (right - 22.0 - fx).max(20.0);
                    if let Some(e) = editing {
                        // Campo in linea col controllo condiviso (raggio 4, bordo d'accento e
                        // anello del focus).
                        widgets::field_box(d, t, Rect::new(fx, y + 1.0, fw, row_h() - 2.0), widgets::FieldLook { focused: true, ..widgets::FieldLook::default() });
                        d.push_clip(fx + 2.0, y, fw - 4.0, row_h());
                        let tw = d.r.etext_width(&e.text);
                        d.etext(&e.text, fx + 4.0, ty, fw - 8.0, row_h(), hex(t.fg));
                        if crate::boundary::ui::blink::show(true) { d.fill((fx + 4.0 + tw).min(fx + fw - 2.0), y + es(4.0), 1.5, row_h() - es(8.0), hex(t.accent)); }
                        d.pop_clip();
                    } else if let Some(f) = folder {
                        d.etext(&f.filter, fx, ty, fw, row_h(), hex(t.accent));
                        let b = self.clear_filter_btn(i);
                        let hot = hover.is_some_and(|(hx, hy)| b.contains(hx, hy));
                        let c = hex(if hot { t.fg } else { t.muted });
                        widgets::icon_button(d, t, Rect::new(b.x + 2.0, b.y + 2.0, b.w - 4.0, b.h - 4.0), crate::entity::style::glyph::CANCEL, crate::entity::style::glyph::Size::Header, crate::entity::style::glyph::Zone::Chrome, hot, c);
                    }
                }
                NodeKind::More => {
                    let Some(f) = folder else { continue };
                    let n_read = f.items.ready().map_or(0, Vec::len);
                    let (text, color): (Cow<'_, str>, _) = match &f.more {
                        More::Loading => (tr("lettura…").into(), crate::entity::style::secondary(t)),
                        More::Failed(e) => (e.split_whitespace().collect::<Vec<_>>().join(" ").into(), t.err),
                        _ => (fill("Carica altre… ({} lette)", &[&n_read.to_string()]).into(), t.accent),
                    };
                    d.etext(&text, tx, ty, (right - tx).max(0.0), row_h(), hex(color));
                }
                NodeKind::Note { note, in_table } => {
                    let (text, color): (Cow<'_, str>, _) = match note {
                        Note::Loading => (tr("lettura…").into(), crate::entity::style::secondary(t)),
                        Note::Empty if *in_table => (tr("Nessuna colonna.").into(), crate::entity::style::secondary(t)),
                        Note::Empty => match folder.filter(|f| !f.filter.is_empty()) {
                            Some(f) => (fill("Nessun elemento con «{}».", &[&f.filter]).into(), crate::entity::style::secondary(t)),
                            None => (tr("Nessun elemento.").into(), crate::entity::style::secondary(t)),
                        },
                        Note::Failed(e) => (e.split_whitespace().collect::<Vec<_>>().join(" ").into(), t.err),
                    };
                    d.etext(&text, tx, ty, (right - tx).max(0.0), row_h(), hex(color));
                }
            }
        }
        // Barra di scorrimento sottile.
        let n = self.rows.len();
        if n > rows {
            let h = (l.h * rows as f32 / n as f32).max(16.0);
            let y = l.y + (l.h - h) * self.scroll as f32 / (n - rows) as f32;
            d.fill(l.x + l.w - 5.0, y, 3.0, h, hex(t.muted).with_alpha(0.35));
        }
        d.pop_clip();
        d.pop_clip();
    }

    /// Disegna il pulsante «mostra/nascondi risorse del database» nella barra SQL.
    pub fn draw_toggle(&self, d: &mut Draw, bar: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        let b = Self::toggle_rect(bar);
        let hot = hover.is_some_and(|(x, y)| b.contains(x, y));
        widgets::toggle_frame(d, t, b, self.visible, hot, true);
        let c = hex(if self.visible { t.accent } else if hot { t.fg } else { t.muted });
        widgets::icon(d, crate::entity::style::glyph::SCHEMA, b, crate::entity::style::glyph::Size::Column, c);
    }

    /// Disegna il pulsante «mostra/nascondi analisi delle sessioni» accanto a quello delle risorse.
    pub fn draw_sessions_toggle(d: &mut Draw, bar: Rect, t: &Theme, active: bool, enabled: bool, hover: Option<(f32, f32)>) {
        let b = Self::sessions_toggle_rect(bar);
        let hot = enabled && hover.is_some_and(|(x, y)| b.contains(x, y));
        widgets::toggle_frame(d, t, b, active, hot, enabled);
        let c = if !enabled {
            hex(t.muted).with_alpha(0.38)
        } else if active {
            hex(t.accent)
        } else if hot {
            hex(t.fg)
        } else {
            hex(t.muted)
        };
        widgets::icon(d, crate::entity::style::glyph::SESSIONS, b, crate::entity::style::glyph::Size::Column, c);
    }
}

/// Spezza `text` in righe larghe al più `w` (a parole; le parole troppo lunghe restano intere).
fn wrap(d: &Draw, text: &str, w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && d.r.etext_width(&cand) > w {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = cand;
            }
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::sql_catalog::{Answer, Obj, Page, Schemas, folder_key, schema_key};

    fn view_with(cat: Catalog) -> SchemaView {
        let mut v = SchemaView { rect: Rect::new(700.0, 0.0, 300.0, 600.0), built_conn: "prod".into(), ..Default::default() };
        v.cat = Some(Arc::new(cat));
        v.quote = ('[', ']');
        v.limit = LimitStyle::Top;
        rebuild(&mut v);
        v
    }

    /// Righe ricalcolate come nel disegno.
    fn rebuild(v: &mut SchemaView) {
        let open = v.expanded.get("prod").cloned().unwrap_or_default();
        let editing = v.filter_edit.as_ref().map(|f| (f.schema.clone(), f.kind));
        v.rows = nodes(v.cat.as_ref().unwrap(), &|k| open.contains(k), editing.as_ref().map(|(s, k)| (s.as_str(), *k)));
    }

    fn edit(v: &mut SchemaView, f: impl FnOnce(&mut Catalog)) {
        f(Arc::make_mut(v.cat.as_mut().unwrap()));
        rebuild(v);
    }

    fn put(c: &mut Catalog, b: &Branch, rows: &[(&str, ObjKind)], more: bool) {
        c.set_loading(b);
        c.apply(b, Answer::Page(Page { rows: rows.iter().map(|(n, k)| Obj::new(*n, *k)).collect(), more }));
    }

    fn cat(engine: Engine) -> Catalog {
        Catalog::new(Schemas { names: vec!["dbo".into(), "sales".into()], default: String::new(), engine })
    }

    #[test]
    fn strip_geometry_and_toggle() {
        let mut v = SchemaView::default();
        let panel = Rect::new(100.0, 40.0, 900.0, 500.0);
        let s = v.strip(panel).unwrap();
        assert_eq!((s.x, s.w), (100.0 + 900.0 - DEFAULT_W, DEFAULT_W));
        v.width = 5000.0;
        assert_eq!(v.strip(panel).unwrap().w, 900.0 - MIN_EDITOR_W);
        assert!(v.strip(Rect::new(0.0, 0.0, 400.0, 100.0)).is_none());
        v.toggle();
        assert!(v.strip(panel).is_none());
        let bar = Rect::new(0.0, 0.0, 500.0, 30.0);
        let tg = SchemaView::toggle_rect(bar);
        let st = SchemaView::sessions_toggle_rect(bar);
        assert!(tg.x + tg.w <= st.x && st.x + st.w <= bar.w && SchemaView::bar_rest(bar).w < tg.x);
    }

    /// Intestazione: ⟳ e ✕ dentro la fascia, non sovrapposti, con spazio per l'etichetta di
    /// sezione; le righe dell'albero restano alte 22 e il loro riquadro è rientrato di 4.
    #[test]
    fn header_buttons_and_row_frames() {
        let v = view_with(cat(Engine::SqlServer));
        let h = v.header();
        let (rb, cb) = (v.refresh_btn(), v.close_btn());
        for b in [rb, cb] {
            assert!(b.x >= h.x && b.y >= h.y && b.x + b.w <= h.x + h.w && b.y + b.h <= h.y + h.h);
        }
        assert!(rb.x + rb.w <= cb.x && cb.x + cb.w <= h.x + h.w);
        let tx = h.x + 12.0 + es(16.0) + es(6.0);
        assert!(tx + 20.0 < rb.x);
        assert_eq!(row_h(), es(style::ROW_H));
        let l = v.list();
        let r = v.row_rect(0);
        assert_eq!((r.x, r.w, r.h), (l.x, l.w, style::ROW_H));
        assert_eq!(style::row_rect(l.x, l.w, r.y, r.h), Rect::new(l.x + style::ROW_INSET, r.y, l.w - 2.0 * style::ROW_INSET, r.h));
    }

    #[test]
    fn rows_expand_insert_and_menu() {
        let mut v = view_with(cat(Engine::SqlServer));
        // Due schemi: solo le loro righe. Aprendo «sales» si chiedono le sue sole tabelle.
        assert_eq!(v.rows.len(), 2);
        let l = v.list();
        let at = |row: usize| l.y + row_h() * (row as f32 + 0.5);
        let sales = Branch::first("sales", ObjKind::Table, "");
        let order = Branch::Columns { schema: "sales".into(), table: "Order".into() };
        assert_eq!(v.mouse_down(750.0, at(1)), Action::Open(sales.clone()));
        assert!(v.expanded["prod"].contains(&schema_key("sales")));
        rebuild(&mut v);
        // Riga 2: la cartella delle tabelle, aperta da sé.
        assert_eq!(v.rows[2].kind, NodeKind::Folder(ObjKind::Table));
        edit(&mut v, |c| {
            c.set_loading(&sales);
            c.set_failed(&sales, "negato")
        });
        // Errore nel ramo: intero nel suggerimento; un click (o riaprire la cartella) riprova.
        assert_eq!(v.rows[3].kind, NodeKind::Note { note: Note::Failed("negato".into()), in_table: false });
        assert_eq!(v.tooltip_at(750.0, at(3)).map(|(_, t)| t.into_owned()), Some("negato".into()));
        assert_eq!(v.mouse_down(750.0, at(3)), Action::Open(sales.clone()));
        assert_eq!(v.mouse_down(750.0, at(2)), Action::None);
        rebuild(&mut v);
        assert_eq!(v.mouse_down(750.0, at(2)), Action::Open(sales.clone()));
        rebuild(&mut v);
        edit(&mut v, |c| put(c, &sales, &[("Order", ObjKind::Table)], true));
        // Già letta: chiuderla e riaprirla non rilegge.
        assert_eq!(v.mouse_down(750.0, at(2)), Action::None);
        rebuild(&mut v);
        assert_eq!(v.mouse_down(750.0, at(2)), Action::None);
        rebuild(&mut v);
        // La tabella: solo le sue colonne, una volta.
        assert_eq!(v.rows[3].kind, NodeKind::Object(ObjKind::Table));
        assert_eq!(v.mouse_down(750.0, at(3)), Action::Open(order.clone()));
        edit(&mut v, |c| c.set_columns("sales", "Order", vec![("id".into(), "int".into())]));
        assert_eq!(v.rows[4].kind, NodeKind::Column);
        assert_eq!(v.mouse_down(750.0, at(3)), Action::None);
        rebuild(&mut v);
        // «Carica altre…» in fondo: la pagina dopo.
        assert_eq!(v.rows[4].kind, NodeKind::More);
        let next = Branch::Objects { schema: "sales".into(), kind: ObjKind::Table, filter: String::new(), offset: 1 };
        assert_eq!(v.mouse_down(750.0, at(4)), Action::Open(next.clone()));
        edit(&mut v, |c| c.set_loading(&next));
        assert_eq!(v.mouse_down(750.0, at(4)), Action::None);
        // «Aggiorna» dal menu: il solo ramo della riga (la cartella da capo anche da «Carica altre…»).
        let m = v.context_menu(750.0, at(2)).unwrap();
        assert!(m.items.iter().any(|i| i.id == M_REFRESH_BRANCH) && m.items.iter().any(|i| i.id == M_REFRESH));
        assert_eq!(v.menu_chosen(M_REFRESH_BRANCH), Action::Open(sales.clone()));
        v.context_menu(750.0, at(4));
        assert_eq!(v.menu_chosen(M_REFRESH_BRANCH), Action::Open(sales.clone()));
        rebuild(&mut v);
        v.expanded.get_mut("prod").unwrap().insert(crate::entity::sql_catalog::object_key("sales", ObjKind::Table, "Order"));
        rebuild(&mut v);
        v.context_menu(750.0, at(4));
        assert_eq!(v.menu_chosen(M_REFRESH_BRANCH), Action::Open(order));
        // Doppio click sulla tabella: nome qualificato con le virgolette del dialetto.
        let y3 = at(3);
        assert_eq!(v.double_click(750.0, y3), Action::Insert("sales.[Order]".into()));
        rebuild(&mut v);
        let m = v.context_menu(750.0, y3).unwrap();
        assert_eq!(m.items[0].id, M_RUN_SELECT);
        // SQL Server non dà la definizione di una tabella: la voce non c'è.
        assert!(!m.items.iter().any(|i| i.id == M_INSERT_DEF));
        assert_eq!(v.menu_chosen(M_RUN_SELECT), Action::Run("SELECT TOP 100 * FROM sales.[Order]".into()));
        v.context_menu(750.0, y3);
        assert_eq!(v.menu_chosen(M_INSERT_NAME), Action::Insert("sales.[Order]".into()));
        assert_eq!(v.menu_chosen(M_REFRESH), Action::Refresh);
        // Bordo sinistro: trascinamento della larghezza.
        assert_eq!(v.mouse_down(700.0, 300.0), Action::Capture);
        v.drag_to(650.0);
        assert_eq!(v.width, 350.0);
        v.end_drag();
        assert!(v.drag.is_none());
    }

    #[test]
    fn folders_filter_and_definitions() {
        let mut c = Catalog::new(Schemas { names: vec!["APP".into()], default: "APP".into(), engine: Engine::Oracle });
        put(&mut c, &Branch::first("APP", ObjKind::Table, ""), &[("T", ObjKind::Table)], false);
        let mut v = view_with(c);
        let l = v.list();
        let at = |row: usize| l.y + row_h() * (row as f32 + 0.5);
        // Schema unico: cartelle in cima; le procedure si aprono con un click.
        let kinds: Vec<NodeKind> = v.rows.iter().map(|n| n.kind.clone()).collect();
        assert_eq!(kinds[..4], [NodeKind::Folder(ObjKind::Table), NodeKind::Object(ObjKind::Table), NodeKind::Folder(ObjKind::View), NodeKind::Folder(ObjKind::MatView)]);
        let procs = v.rows.iter().position(|n| n.kind == NodeKind::Folder(ObjKind::Procedure)).unwrap();
        let branch = Branch::first("APP", ObjKind::Procedure, "");
        assert_eq!(v.mouse_down(750.0, at(procs)), Action::Open(branch.clone()));
        assert!(v.expanded["prod"].contains(&folder_key("APP", ObjKind::Procedure)));
        edit(&mut v, |c| put(c, &branch, &[("CALCOLA", ObjKind::Procedure)], false));
        // Una procedura: niente freccia né SELECT, ma la definizione.
        let p = procs + 1;
        assert_eq!(v.rows[p].kind, NodeKind::Object(ObjKind::Procedure));
        assert_eq!(v.mouse_down(750.0, at(p)), Action::None);
        let m = v.context_menu(750.0, at(p)).unwrap();
        assert!(!m.items.iter().any(|i| i.id == M_RUN_SELECT));
        assert!(m.items.iter().any(|i| i.id == M_INSERT_DEF));
        assert_eq!(v.menu_chosen(M_INSERT_DEF), Action::Definition(Branch::Definition { schema: "APP".into(), kind: ObjKind::Procedure, name: "CALCOLA".into() }));
        // Filtro: dal menu si scrive in linea, Invio lo applica (prima pagina con il filtro).
        v.context_menu(750.0, at(p));
        assert_eq!(v.menu_chosen(M_FILTER), Action::Focus);
        assert!(v.filtering());
        rebuild(&mut v);
        assert_eq!(v.rows[procs + 1].kind, NodeKind::Filter);
        for ch in "calx".chars() {
            v.filter_char(ch);
        }
        assert_eq!(v.filter_key(0x08), Some(Action::None));
        assert_eq!(v.filter_key(0x41), None);
        assert_eq!(v.filter_key(0x0D), Some(Action::Open(Branch::first("APP", ObjKind::Procedure, "cal"))));
        assert!(!v.filtering());
        edit(&mut v, |c| put(c, &Branch::first("APP", ObjKind::Procedure, "cal"), &[], false));
        // Filtro attivo: la sua riga resta, con «✕» per toglierlo; Esc annulla la scrittura.
        let f = procs + 1;
        assert_eq!(v.rows[f].kind, NodeKind::Filter);
        let x = v.clear_filter_btn(f).x + 5.0;
        assert_eq!(v.mouse_down(x, at(f)), Action::Open(branch.clone()));
        assert_eq!(v.mouse_down(750.0, at(f)), Action::Focus);
        assert_eq!(v.filter_key(0x1B), Some(Action::None));
        assert!(!v.filtering());
        let m = v.context_menu(750.0, at(f)).unwrap();
        assert!(m.items.iter().any(|i| i.id == M_CLEAR_FILTER));
        assert_eq!(v.menu_chosen(M_CLEAR_FILTER), Action::Open(branch));
        // Un click altrove annulla la scrittura del filtro.
        v.context_menu(750.0, at(f));
        v.menu_chosen(M_FILTER);
        v.mouse_down(750.0, at(0));
        assert!(!v.filtering());
    }
}
