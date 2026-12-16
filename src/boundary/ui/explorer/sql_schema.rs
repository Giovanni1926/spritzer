//! Explorer del database a destra dell'editor dei file `.sql`: albero espandibile schemi →
//! tabelle e viste → colonne (con il tipo) dal catalogo della connessione scelta nella barra SQL.
//!
//! ```text
//! ┌ query.sql ──────────── Salva ✕ ┬ DATABASE · prod ── ⟳ ✕ ┐
//! │ ● prod ▾  ▶ Esegui …       [▥] │ ▾ dbo                   │  [▥] = mostra/nasconde
//! │ SELECT …                       │   ▸ T clienti           │
//! │                                │   ▾ T ordini            │
//! │                                │       id        int     │
//! └────────────────────────────────┴─────────────────────────┘
//! ```
//!
//! Si legge solo ciò che si apre: all'inizio i nomi degli schemi, poi le tabelle dello schema
//! aperto e le colonne della tabella aperta, in background nel thread della connessione
//! (src/boundary/system/sql_catalog.rs), che sveglia la UI. Nel ramo aperto «lettura…», l'errore
//! (click o riapertura per riprovare) o che è vuoto. Qui solo stato dell'albero, disegno con `Draw`
//! nei colori del tema (come l'albero dei file) e mouse. Click su una riga: espande o chiude; doppio
//! click: inserisce il nome nell'editor al cursore; tasto destro: SELECT delle prime 100 righe nel
//! dialetto (inserita o eseguita), nome, aggiorna il ramo o tutto. Bordo sinistro trascinabile.

use crate::boundary::platform::clipboard;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::platform::window::{PromptColors, Window};
use crate::boundary::system::sql::{self as runner, catalog};
use crate::boundary::ui::es;
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::menu::{Menu, MenuItem};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{Auth, Engine, LimitStyle, SqlConfig, SqlConnection, password_attr};
use crate::entity::sql_catalog::{Branch, Catalog, Node, NodeKind, Note, TableKind, nodes, open_unread, quote_ident, select_first};
use crate::entity::theme::Theme;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Larghezza iniziale e minima della colonna; spazio minimo lasciato all'editor.
pub const DEFAULT_W: f32 = 280.0;
pub const MIN_W: f32 = 170.0;
pub const MIN_EDITOR_W: f32 = 320.0;
/// Intestazione della colonna (come quella dell'editor).
const HEADER_H: f32 = 34.0;
/// Pulsante «mostra/nascondi» nella barra SQL.
const TOGGLE_W: f32 = 30.0;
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

fn row_h() -> f32 {
    es(22.0)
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
    /// Leggere (o rileggere) questo ramo: aperto e non ancora letto, o «Aggiorna» dal suo menu.
    Open(Branch),
}

pub struct SchemaView {
    /// Colonna mostrata (pulsante nella barra SQL).
    pub visible: bool,
    /// Larghezza voluta (DIP); quella reale la limita lo spazio dell'editor.
    pub width: f32,
    /// Righe espanse di ogni connessione: cambiandola non si aprono (né si leggono) rami omonimi.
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

    /// Pulsante «mostra/nascondi» in fondo a destra della barra SQL `bar`.
    pub fn toggle_rect(bar: Rect) -> Rect {
        Rect::new(bar.x + bar.w - TOGGLE_W - 6.0, bar.y + 4.0, TOGGLE_W, bar.h - 8.0)
    }

    /// Barra SQL senza lo spazio del pulsante (la disegna e la gestisce `sql_panel`).
    pub fn bar_rest(bar: Rect) -> Rect {
        Rect::new(bar.x, bar.y, (bar.w - TOGGLE_W - 10.0).max(0.0), bar.h)
    }

    pub fn toggle(&mut self) {
        self.visible = !self.visible;
        self.drag = None;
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
        Rect::new(h.x + h.w - 58.0, h.y + 6.0, 24.0, h.h - 12.0)
    }

    fn close_btn(&self) -> Rect {
        let h = self.header();
        Rect::new(h.x + h.w - 30.0, h.y + 6.0, 24.0, h.h - 12.0)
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

    /// Nome di una riga come va scritto nella query: schema, tabella qualificata o colonna; `None`
    /// per gli avvisi.
    fn name_of(&self, n: &Node) -> Option<String> {
        let cat = self.cat.as_ref()?;
        let s = cat.schemas.get(n.schema)?;
        let table = || s.tables.ready()?.get(n.table);
        match n.kind {
            NodeKind::Schema => Some(quote_ident(&s.name, self.quote)),
            NodeKind::Table(_) => Some(cat.qualified(&s.name, &table()?.name, self.quote)),
            NodeKind::Column => table()?.columns.ready()?.get(n.column).map(|c| quote_ident(&c.name, self.quote)),
            NodeKind::Note { .. } => None,
        }
    }

    /// Espande o chiude la riga `i`. Espandendo un ramo non ancora letto (o fallito) lo restituisce:
    /// va chiesto.
    fn toggle_row(&mut self, i: usize) -> Option<Branch> {
        let n = self.rows.get(i)?;
        if !n.has_children || n.key.is_empty() {
            return None;
        }
        let open = self.expanded.entry(self.built_conn.clone()).or_default();
        self.version += 1;
        if open.remove(&n.key) {
            return None;
        }
        open.insert(n.key.clone());
        let cat = self.cat.as_ref()?;
        let s = cat.schemas.get(n.schema)?;
        let read = match n.kind {
            NodeKind::Schema => s.tables.ready().is_some(),
            _ => s.tables.ready()?.get(n.table)?.columns.ready().is_some(),
        };
        if read { None } else { cat.branch(n) }
    }

    // ---------- mouse ----------

    /// Click sinistro dentro la colonna.
    pub fn mouse_down(&mut self, x: f32, y: f32) -> Action {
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
        if let Some(i) = self.row_at(x, y) {
            self.sel = Some(i);
            // Click sull'errore di un ramo: si riprova.
            let n = &self.rows[i];
            let retry = if matches!(n.kind, NodeKind::Note { note: Note::Failed(_), .. }) { self.cat.as_ref().and_then(|c| c.branch(n)) } else { None };
            if let Some(b) = retry.or_else(|| self.toggle_row(i)) {
                return Action::Open(b);
            }
        }
        Action::None
    }

    /// Doppio click: il nome della riga va nell'editor (il primo click aveva espanso o chiuso la
    /// riga: si torna com'era).
    pub fn double_click(&mut self, x: f32, y: f32) -> Action {
        let Some(i) = self.row_at(x, y) else { return Action::None };
        let Some(n) = self.rows.get(i).cloned() else { return Action::None };
        if matches!(n.kind, NodeKind::Schema | NodeKind::Note { .. }) {
            return Action::None;
        }
        self.toggle_row(i);
        self.name_of(&n).map_or(Action::None, Action::Insert)
    }

    /// Menu contestuale della riga sotto il punto (tabelle, viste e colonne); `None` fuori.
    pub fn context_menu(&mut self, x: f32, y: f32) -> Option<Menu> {
        if !self.list().contains(x, y) {
            return None;
        }
        let row = self.row_at(x, y).and_then(|i| self.rows.get(i).cloned());
        self.sel = self.row_at(x, y);
        self.menu_row = row.clone();
        let mut items = Vec::new();
        if let Some(n) = &row {
            if matches!(n.kind, NodeKind::Table(_)) {
                let short = match self.limit {
                    LimitStyle::Top => "TOP 100",
                    LimitStyle::Limit => "LIMIT 100",
                    LimitStyle::FetchFirst => "FETCH FIRST 100",
                };
                items.push(MenuItem::new(M_RUN_SELECT, "Esegui SELECT delle prime 100 righe").shortcut(short));
                items.push(MenuItem::new(M_INSERT_SELECT, "Inserisci SELECT delle prime 100 righe").shortcut(short));
                items.push(MenuItem::separator());
            }
            match n.kind {
                NodeKind::Note { note: Note::Failed(_), .. } => items.push(MenuItem::new(M_COPY_ERROR, "Copia l'errore")),
                NodeKind::Note { .. } => {}
                _ => {
                    if n.kind != NodeKind::Schema {
                        items.push(MenuItem::new(M_INSERT_NAME, "Inserisci il nome nell'editor"));
                    }
                    items.push(MenuItem::new(M_COPY_NAME, "Copia il nome"));
                }
            }
            if !items.is_empty() {
                items.push(MenuItem::separator());
            }
            // Solo il ramo della riga: le tabelle di uno schema o le colonne di una tabella.
            let branch = self.cat.as_ref().and_then(|c| c.branch(n));
            if let Some(Branch::Tables { schema: name } | Branch::Columns { table: name, .. }) = branch.filter(|b| !matches!(b, Branch::Tables { schema } if schema.is_empty())) {
                items.push(MenuItem::new(M_REFRESH_BRANCH, &fill("Aggiorna «{}»", &[&name])));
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
        if id == M_REFRESH_BRANCH {
            return self.cat.as_ref().and_then(|c| c.branch(&n)).map_or(Action::None, Action::Open);
        }
        if let (M_COPY_ERROR, NodeKind::Note { note: Note::Failed(e), .. }) = (id, &n.kind) {
            clipboard::set_text(e);
            return Action::None;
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
        // L'errore di un ramo di solito non ci sta in una riga: intero nel suggerimento.
        let i = self.row_at(x, y)?;
        let NodeKind::Note { note: Note::Failed(e), .. } = &self.rows[i].kind else { return None };
        let l = self.list();
        Some((Rect::new(l.x, l.y + (i - self.scroll) as f32 * row_h(), l.w, row_h()), e.clone().into()))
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
            // Rami aperti e mai letti (schema unico, rami rimasti espansi dopo «Aggiorna»): si
            // leggono senza un click, ma senza aprire finestre per la password.
            let unread = open_unread(c, &|k| open.contains(k));
            if !unread.is_empty() {
                if !load_quiet(conn, unread.clone()) {
                    unread.into_iter().for_each(|b| catalog::fail_branch(&conn_name, b, tr("connessione non aperta")));
                }
                state = catalog::state(&conn_name);
                cat = ready(state.clone());
            }
        }
        // Righe dal catalogo, ricalcolate solo se cambia il catalogo o un'espansione.
        if !same(&cat) {
            // Altra connessione: si torna in cima. Lo stesso catalogo con un ramo in più (o in meno)
            // lascia la posizione e la riga selezionata.
            let keep = conn_name == self.built_conn && cat.is_some();
            let sel = self.sel.and_then(|i| self.rows.get(i)).map(|n| n.key.clone()).filter(|k| !k.is_empty());
            let rows = cat.as_ref().map(|c| nodes(c, &|k| open.contains(k))).unwrap_or_default();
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
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.mantle));
        let edge_hot = self.drag.is_some() || hover.is_some_and(|(x, y)| self.over_edge(x, y));
        d.fill(r.x, r.y, if edge_hot { 3.0 } else { 1.0 }, r.h, hex(if edge_hot { t.accent } else { t.surface }));

        // Intestazione: DATABASE · connessione, ⟳ e ✕.
        let h = self.header();
        d.fill(h.x + 1.0, h.y + h.h - 1.0, h.w - 1.0, 1.0, hex(t.surface));
        let title = match conn {
            Some(c) => format!("{} · {}", tr("DATABASE"), c.name.trim().to_uppercase()),
            None => tr("DATABASE").to_string(),
        };
        let rb = self.refresh_btn();
        // Icona del motore prima del titolo (solo con una connessione scelta).
        let mut tx = h.x + 12.0;
        if let Some(c) = conn {
            let side = es(16.0);
            Icon::Sql(c.engine()).draw(d, t, tx, h.y + (h.h - side) / 2.0, side, 1.0);
            tx += side + es(6.0);
        }
        d.etext(&title, tx, h.y + (h.h - es(18.0)) / 2.0, (rb.x - tx - 4.0).max(0.0), es(20.0), hex(t.muted));
        for (b, glyph) in [(rb, "⟳"), (self.close_btn(), "✕")] {
            if hover.is_some_and(|(x, y)| b.contains(x, y)) {
                d.fill(b.x, b.y, b.w, b.h, hex(t.surface));
            }
            // ⟳ acceso mentre gli schemi si rileggono (l'albero di prima resta a vista).
            let busy = b == rb && catalog::refreshing(&self.built_conn);
            d.icon(glyph, b.x + 6.0, b.y + 2.0, b.w, b.h, hex(if busy { t.accent } else { t.muted }));
        }

        let l = self.list();
        d.push_clip(l.x, l.y, l.w, l.h);
        let msg: Option<(String, bool)> = match (&state, conn) {
            (_, None) => Some((tr("Scegli una connessione nella barra SQL.").into(), false)),
            _ if self.note.is_some() => self.note.clone().map(|n| (n, true)),
            (None, Some(_)) => Some((tr("Premi ⟳ per esplorare il database (si apre la connessione).").into(), false)),
            (Some(catalog::State::Loading), _) => Some((tr("Lettura degli schemi…").into(), false)),
            (Some(catalog::State::Failed(e)), _) => Some((e.clone(), true)),
            (Some(catalog::State::Ready(c)), _) if c.schemas.is_empty() => Some((tr("Nessuna tabella.").into(), false)),
            _ => None,
        };
        if let Some((text, err)) = msg {
            // Testo a capo a mano: righe del messaggio, al più quante ne stanno.
            let mut y = l.y + es(6.0);
            for line in wrap(d, &text, l.w - 24.0).into_iter().take(12) {
                d.etext(&line, l.x + 12.0, y, l.w - 20.0, es(20.0), hex(if err { t.err } else { t.muted }));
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
            if self.sel == Some(i) {
                d.fill(l.x + 1.0, y, l.w - 1.0, row_h(), hex(t.surface));
                d.fill(l.x + 1.0, y, 3.0, row_h(), hex(t.accent));
            } else if hovered == Some(i) {
                d.fill(l.x + 1.0, y, l.w - 1.0, row_h(), hex(t.surface).with_alpha(0.5));
            }
            let x = l.x + 10.0 + n.depth as f32 * es(14.0);
            if n.has_children {
                d.icon(if n.expanded { "▾" } else { "▸" }, x, y + es(3.0), es(14.0), row_h(), hex(t.muted));
            }
            let s = &cat.schemas[n.schema];
            let tx = x + es(14.0);
            let right = l.x + l.w - 8.0;
            let table = || s.tables.ready().and_then(|v| v.get(n.table));
            match &n.kind {
                NodeKind::Schema => {
                    let label = if s.name.is_empty() { tr("(senza schema)").to_string() } else { s.name.clone() };
                    d.etext(&label, tx, y + es(3.0), (right - tx).max(0.0), row_h(), hex(t.fg));
                    // Quante tabelle ha, una volta lette.
                    if let Some(v) = s.tables.ready() {
                        let count = format!("{}{}", v.len(), if s.truncated { "+" } else { "" });
                        let cw = d.r.etext_width(&count);
                        d.etext(&count, right - cw, y + es(3.0), cw + 4.0, row_h(), hex(t.muted));
                    }
                }
                NodeKind::Table(kind) => {
                    let Some(tb) = table() else { continue };
                    // Badge del tipo: T tabella, V vista.
                    let (letter, color) = if *kind == TableKind::View { ("V", t.ok) } else { ("T", t.accent) };
                    let bw = es(14.0);
                    d.fill_round(tx, y + (row_h() - bw) / 2.0, bw, bw, 3.0, hex(color).with_alpha(0.25));
                    let lw = d.r.etext_width(letter);
                    d.etext(letter, tx + (bw - lw) / 2.0, y + es(3.0), bw, row_h(), hex(color));
                    let nx = tx + bw + 6.0;
                    d.etext(&tb.name, nx, y + es(3.0), (right - nx).max(0.0), row_h(), hex(t.fg));
                }
                NodeKind::Column => {
                    let Some(c) = table().and_then(|tb| tb.columns.ready()?.get(n.column)) else { continue };
                    let tw = d.r.etext_width(&c.type_name).min(l.w * 0.45);
                    let name_w = (right - tw - 8.0 - tx).max(0.0);
                    d.etext(&c.name, tx, y + es(3.0), name_w, row_h(), hex(t.fg).with_alpha(0.85));
                    d.etext(&c.type_name, right - tw, y + es(3.0), tw + 2.0, row_h(), hex(t.muted));
                }
                NodeKind::Note { note, in_table } => {
                    let (text, color): (Cow<'_, str>, _) = match note {
                        Note::Loading => (tr("lettura…").into(), t.muted),
                        Note::Empty => (tr(if *in_table { "Nessuna colonna." } else { "Nessuna tabella." }).into(), t.muted),
                        Note::Truncated => (tr("Elenco troppo lungo: non tutte le tabelle sono state lette.").into(), t.warn),
                        Note::Failed(e) => (e.split_whitespace().collect::<Vec<_>>().join(" ").into(), t.err),
                    };
                    d.etext(&text, tx, y + es(3.0), (right - tx).max(0.0), row_h(), hex(color));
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

    /// Disegna il pulsante «mostra/nascondi» nella barra SQL.
    pub fn draw_toggle(&self, d: &mut Draw, bar: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        let b = Self::toggle_rect(bar);
        let hot = hover.is_some_and(|(x, y)| b.contains(x, y));
        if self.visible {
            d.fill(b.x, b.y, b.w, b.h, hex(t.surface));
        } else if hot {
            d.fill(b.x, b.y, b.w, b.h, hex(t.surface).with_alpha(0.5));
        }
        d.outline(b.x, b.y, b.w, b.h, hex(t.surface), 1.0);
        // Icona: pannello con la colonna a destra.
        let (ix, iy, iw, ih) = (b.x + 8.0, b.y + (b.h - 12.0) / 2.0, b.w - 16.0, 12.0);
        let c = hex(if self.visible || hot { t.fg } else { t.muted });
        d.outline(ix, iy, iw, ih, c, 1.0);
        d.fill(ix + iw - 5.0, iy, 5.0, ih, c);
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
    use crate::entity::sql_catalog::{Schemas, Tables, node_key};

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
        v.rows = nodes(v.cat.as_ref().unwrap(), &|k| open.contains(k));
    }

    fn edit(v: &mut SchemaView, f: impl FnOnce(&mut Catalog)) {
        f(Arc::make_mut(v.cat.as_mut().unwrap()));
        rebuild(v);
    }

    fn cat() -> Catalog {
        Catalog::new(Schemas { names: vec!["dbo".into(), "sales".into()], default: String::new() })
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
        assert!(tg.x + tg.w <= bar.w && SchemaView::bar_rest(bar).w < tg.x);
    }

    #[test]
    fn rows_expand_insert_and_menu() {
        let mut v = view_with(cat());
        // Due schemi: solo le loro righe. Aprendo «sales» si chiedono le sue sole tabelle.
        assert_eq!(v.rows.len(), 2);
        let l = v.list();
        let at = |row: usize| l.y + row_h() * (row as f32 + 0.5);
        let sales = Branch::Tables { schema: "sales".into() };
        let order = Branch::Columns { schema: "sales".into(), table: "Order".into() };
        assert_eq!(v.mouse_down(750.0, at(1)), Action::Open(sales.clone()));
        assert!(v.expanded["prod"].contains(&node_key("sales", None)));
        edit(&mut v, |c| c.set_failed(&sales, "negato"));
        // Errore nel ramo: intero nel suggerimento; un click (o riaprirlo) riprova.
        assert_eq!(v.rows.len(), 3);
        assert_eq!(v.tooltip_at(750.0, at(2)).map(|(_, t)| t.into_owned()), Some("negato".into()));
        assert_eq!(v.mouse_down(750.0, at(2)), Action::Open(sales.clone()));
        assert_eq!(v.mouse_down(750.0, at(1)), Action::None);
        assert_eq!(v.mouse_down(750.0, at(1)), Action::Open(sales.clone()));
        edit(&mut v, |c| c.set_tables("sales", Tables { rows: vec![("Order".into(), TableKind::Table)], truncated: false }));
        assert_eq!(v.rows.len(), 3);
        // Già letto: chiuderlo e riaprirlo non rilegge.
        assert_eq!(v.mouse_down(750.0, at(1)), Action::None);
        assert_eq!(v.mouse_down(750.0, at(1)), Action::None);
        // La tabella: solo le sue colonne, una volta.
        assert_eq!(v.mouse_down(750.0, at(2)), Action::Open(order.clone()));
        edit(&mut v, |c| c.set_columns("sales", "Order", vec![("id".into(), "int".into())]));
        assert_eq!(v.rows.len(), 4);
        assert_eq!(v.mouse_down(750.0, at(2)), Action::None);
        rebuild(&mut v);
        // «Aggiorna» dal menu: il solo ramo della riga.
        let m = v.context_menu(750.0, at(1)).unwrap();
        assert!(m.items.iter().any(|i| i.id == M_REFRESH_BRANCH) && m.items.iter().any(|i| i.id == M_REFRESH));
        assert_eq!(v.menu_chosen(M_REFRESH_BRANCH), Action::Open(sales));
        v.context_menu(750.0, at(2));
        assert_eq!(v.menu_chosen(M_REFRESH_BRANCH), Action::Open(order));
        // Doppio click sulla tabella: nome qualificato con le virgolette del dialetto.
        let y2 = l.y + row_h() * 2.5;
        assert_eq!(v.double_click(750.0, y2), Action::Insert("sales.[Order]".into()));
        let m = v.context_menu(750.0, y2).unwrap();
        assert_eq!(m.items[0].id, M_RUN_SELECT);
        assert_eq!(v.menu_chosen(M_RUN_SELECT), Action::Run("SELECT TOP 100 * FROM sales.[Order]".into()));
        v.context_menu(750.0, y2);
        assert_eq!(v.menu_chosen(M_INSERT_NAME), Action::Insert("sales.[Order]".into()));
        assert_eq!(v.menu_chosen(M_REFRESH), Action::Refresh);
        // Bordo sinistro: trascinamento della larghezza.
        assert_eq!(v.mouse_down(700.0, 300.0), Action::Capture);
        v.drag_to(650.0);
        assert_eq!(v.width, 350.0);
        v.end_drag();
        assert!(v.drag.is_none());
    }
}
