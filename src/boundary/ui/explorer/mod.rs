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
mod editor;
mod file_ops;
pub mod git_section;
mod image;
mod preview;
pub mod sessions_section;
mod sql_panel;
mod sql_complete;
mod sql_hooks;
mod sql_schema;

use crate::entity::file_tree as tree;
use crate::entity::workdoc::{DocKind, OpenDoc};

use crate::entity::layout::Rect;
use crate::boundary::platform::gfx::{Draw, hex};
use crate::entity::theme::Theme;
use crate::boundary::ui::header::CursorKind;
use crate::boundary::ui::menu::{Menu, MenuItem};
use diff::DiffView;
use api_form::{Out as FormOut, Ui};
use editor::{Btn, Editor, KeyOut, Mode};
use git_section::GitView;
use sessions_section::{Hit as SessionHit, SessionsView};
use crate::boundary::system::sessions::SessionInfo;
use image::ImageViewer;
use std::path::{Path, PathBuf};
use crate::boundary::platform::window::{Answer, MessageKind, PromptColors, Window, mods};

use crate::boundary::ui::es;
use crate::entity::config::DEFAULT_EDITOR_FRAC;
const PANEL_HEADER_H: f32 = 30.0;
const ROW_H: f32 = 22.0;

/// Stesso percorso, secondo le regole di Windows.
fn rules_same(a: &Path, b: &Path) -> bool {
    crate::entity::file_ops::same_path(a, b)
}

/// Altezza di una riga dell'albero alla scala corrente del testo degli explorer.
fn row_h() -> f32 {
    crate::boundary::ui::es(ROW_H)
}

/// Altezza dell'intestazione del pannello alla scala corrente.
fn panel_header_h() -> f32 {
    crate::boundary::ui::es(PANEL_HEADER_H)
}
const MIN_EDITOR_W: f32 = 320.0;
/// Spazio minimo lasciato ai terminali quando l'editor è aperto.
const MIN_PANES_W: f32 = 240.0;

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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    None,
    /// Selezione col mouse nell'editor.
    Select,
    /// Bordo sinistro del pannello: x del click e larghezza dell'editor in quel momento.
    Resize { x0: f32, w0: f32 },
    /// Pollice di una scrollbar dell'editor: verticale?, scarto dal bordo del pollice.
    Thumb { v: bool, off: f32 },
    /// Trascinamento dentro il Modulo dell'API explorer (lo gestisce `api_form`).
    Form,
    /// Divisore o selezione nel pannello risultati SQL (lo gestisce `sql_panel`).
    Sql,
    /// Bordo sinistro dell'explorer del database (lo gestisce `sql_schema`).
    Schema,
    /// Pressione su una riga dell'albero: può diventare un trascinamento (`row_drag`).
    Row,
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

/// Rinomina in linea nell'albero (nome da modificare, niente popup).
struct Renaming {
    path: PathBuf,
    name: String,
    /// Il nome attuale è selezionato: il primo carattere scritto lo sostituisce.
    sel_all: bool,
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
/// 5/6 nuova richiesta API REST/SOAP, 7 copia, 8 taglia, 9 incolla).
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
    /// Diff di un file toccato (click sulla sezione MODIFICHE git), in sola lettura.
    diff: Option<DiffView>,
    /// Zoom del render dei file (`Ctrl+=`/`Ctrl+-`/`Ctrl+0` col pannello attivo): scala
    /// editor e anteprima; il visualizzatore lo applica alla dimensione dell'immagine.
    zoom: f32,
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
    /// L'ultimo click è stato sull'albero: Ctrl+C/X/V agiscono sulla voce selezionata.
    tree_focus: bool,
    /// Voce selezionata dell'albero (ultima cliccata).
    sel: Option<PathBuf>,
    /// Trascinamento di una riga dell'albero in corso.
    row_drag: Option<file_ops::RowDrag>,
    /// Voce dell'albero trascinata fuori dalla finestra (`file_ops::drop_files`).
    dragged_out: Option<PathBuf>,
    /// L'incolla in corso viene da «Taglia»: a fine spostamento gli appunti si svuotano.
    clear_clip: bool,
    /// Caret di sistema creato (posiziona la finestra dell'IME e segue gli strumenti di accessibilità).
    caret: bool,
    /// Menu chiesto dal Modulo dell'API explorer o dalla barra SQL, da aprire da `App`
    /// ([`Explorer::take_menu`]).
    menu: Option<(Menu, f32, f32)>,
    /// Sezione `[sql]` di `config.toml` (connessioni dei file `.sql`), aggiornata da `App`.
    sql_cfg: crate::entity::sql::SqlConfig,
    /// Explorer del database a destra dei file `.sql` e completamento dei nomi (`sql_schema.rs`,
    /// `sql_complete.rs`, agganci in `sql_hooks.rs`).
    schema: sql_schema::SchemaView,
    complete: Option<sql_complete::Popup>,
    /// Il completamento aspetta rami del catalogo in lettura: posizione del cursore e catalogo da
    /// cui è stato calcolato (si rifà quando cambia, se il cursore è ancora lì).
    complete_wait: Option<(crate::entity::text::buffer::Pos, std::sync::Arc<crate::entity::sql_catalog::Catalog>)>,
}

/// Messaggio modale sulla finestra principale, nei colori del tema (`Cancel` se non c'è ancora
/// una finestra).
fn message(win: Option<Window>, t: &'static Theme, text: &str, kind: MessageKind) -> Answer {
    let Some(win) = win else { return Answer::Cancel };
    let colors = PromptColors { bg: t.mantle, fg: t.fg, muted: t.muted, field: t.surface, accent: t.accent, warn: t.warn, err: t.err };
    win.message(text, kind, colors)
}

impl Explorer {
    pub fn new(visible: bool, editor_frac: f32, theme: &'static Theme) -> Self {
        Self {
            visible,
            tree: tree::Tree::default(),
            editor: None,
            image: None,
            diff: None,
            zoom: 1.0,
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
            sel: None,
            row_drag: None,
            dragged_out: None,
            clear_clip: false,
            caret: false,
            menu: None,
            sql_cfg: Default::default(),
            schema: Default::default(),
            complete: None,
            complete_wait: None,
        }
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

    /// Un foglio `.sql` senza terminali accanto prende tutto lo spazio.
    fn fills(&self, free_w: Option<f32>) -> Option<f32> {
        free_w.filter(|_| self.editor.as_ref().is_some_and(|e| e.sql.is_some()))
    }

    fn editor_w(&self, avail: f32, free_w: Option<f32>) -> f32 {
        if !self.visible || (self.editor.is_none() && self.image.is_none() && self.diff.is_none()) || avail <= 0.0 {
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
    }

    /// Cartella radice dell'albero (vuota senza workspace).
    pub fn root(&self) -> &Path {
        &self.tree.root
    }

    pub fn editor_open(&self) -> bool {
        self.visible && (self.editor.is_some() || self.image.is_some() || self.diff.is_some())
    }

    /// Zoom del render dei file (1 = 100%).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = z.clamp(0.5, 3.0);
    }

    /// L'editor ha la tastiera?
    pub fn focus_editor(&self) -> bool {
        self.focus && self.editor_open()
    }

    /// Percorso del documento mostrato nel pannello (editor, anteprima, immagine o diff).
    fn document_path(&self) -> Option<PathBuf> {
        self.editor
            .as_ref()
            .map(|e| e.path.clone())
            .or_else(|| self.image.as_ref().map(|v| v.path.clone()))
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
        if self.schema_menu(id) {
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
        self.completion_arrived();
    }

    /// Esegue l'istruzione sotto il cursore, la selezione o (`all`) tutto il file `.sql` sulla
    /// connessione scelta. Senza connessione apre il menu per sceglierla; la password viene dalla
    /// Gestione credenziali o si chiede (e resta solo nel thread della connessione).
    fn sql_run(&mut self, all: bool) {
        use crate::boundary::system::sql as runner;
        use crate::entity::sql::{modifies_data, password_attr, split, statement_at};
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
            let mut cs = conn.connection_string();
            if cs.is_empty() {
                p.fail(crate::entity::i18n::tr("La connessione non ha né un driver né un DSN: completala nelle impostazioni (scheda SQL)."));
                return;
            }
            if conn.needs_password() {
                let saved = crate::boundary::platform::secrets::get(&runner::secret_key(&name));
                let pwd = saved.or_else(|| {
                    let w = win?;
                    let colors = PromptColors { bg: theme.mantle, fg: theme.fg, muted: theme.muted, field: theme.surface, accent: theme.accent, warn: theme.warn, err: theme.err };
                    let label = crate::entity::i18n::fill("Password di «{}» per la connessione «{}»", &[conn.user.trim(), &name]);
                    w.prompt_secret("SQL", &label, colors)
                });
                let Some(pwd) = pwd else { return };
                cs.push(';');
                cs.push_str(&password_attr(&pwd));
            }
            Some(cs)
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

    /// Una risposta dell'API explorer è arrivata (`Wake::Api`).
    pub fn on_api_reply(&mut self) {
        if let Some(f) = self.editor.as_mut().and_then(|e| e.form.as_deref_mut()) {
            f.on_reply();
        }
    }

    // ---------- geometria ----------

    /// Il punto è in una delle aree dell'explorer (albero, editor, git)?
    fn own(&self, x: f32, y: f32) -> bool {
        self.panel_rect().is_some_and(|r| r.contains(x, y)) || self.tree_col().contains(x, y) || self.git_rect().contains(x, y)
    }

    /// Colonna dell'albero: in basso nella colonna di sinistra, sotto la sezione workspace.
    fn tree_col(&self) -> Rect {
        let c = self.cols;
        if c.tree_w <= 0.0 {
            return Rect::new(0.0, c.top, 0.0, 0.0);
        }
        Rect::new(0.0, c.tree_top, c.tree_w, (c.bottom - c.tree_top).max(0.0))
    }

    /// Area dell'editor: il pannello senza l'explorer del database dei file `.sql` (a destra).
    fn editor_rect(&self) -> Option<Rect> {
        let p = self.panel_rect()?;
        Some(match self.schema_rect() {
            Some(s) => Rect::new(p.x, p.y, (s.x - p.x).max(0.0), p.h),
            None => p,
        })
    }

    /// Il pannello apre a destra della colonna di sinistra (l'albero resta a vista accanto).
    fn panel_rect(&self) -> Option<Rect> {
        if self.editor.is_none() && self.image.is_none() && self.diff.is_none() {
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
        let e = self.panel_rect()?;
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

    /// Chiude tutto ciò che appartiene al workspace: editor/anteprima, immagine, diff e righe
    /// in linea (l'albero e la sezione git si aggiornano col prossimo workspace).
    pub fn close_documents(&mut self) {
        self.creating = None;
        self.renaming = None;
        self.editor = None;
        self.image = None;
        self.diff = None;
        self.blur();
        self.drag = Drag::None;
    }

    /// Il documento mostrato (file e vista), se c'è: editor, anteprima, modulo, immagine o diff.
    pub fn current_doc(&self) -> Option<OpenDoc> {
        if let Some(e) = self.editor.as_ref().filter(|e| !e.path.as_os_str().is_empty()) {
            let kind = match e.mode {
                Mode::Edit => DocKind::Edit,
                Mode::Split => DocKind::Split,
                Mode::Preview => DocKind::Preview,
                Mode::Form => DocKind::Form,
            };
            return Some(OpenDoc { path: e.path.clone(), kind });
        }
        if let Some(v) = &self.image {
            return Some(OpenDoc { path: v.path.clone(), kind: DocKind::Image });
        }
        self.diff.as_ref().map(|d| OpenDoc { path: d.path.clone(), kind: DocKind::Diff })
    }

    /// Riapre un documento ricordato (se il file esiste ancora) con la sua vista, senza prendere
    /// la tastiera. `root` è la cartella del workspace. Non chiede conferma: va chiamato con
    /// nessun documento aperto.
    pub fn restore_doc(&mut self, doc: &OpenDoc, root: &Path) {
        if !doc.path.is_file() {
            return;
        }
        match doc.kind {
            DocKind::Image => self.open(&doc.path),
            DocKind::Diff => self.open_diff(&doc.path),
            kind => {
                self.open(&doc.path);
                if let Some(e) = self.editor.as_mut() {
                    e.root = Some(root.to_path_buf()).filter(|r| !r.as_os_str().is_empty());
                    let wanted = match kind {
                        DocKind::Split if e.is_markdown() => Some(Mode::Split),
                        DocKind::Preview if e.is_markdown() => Some(Mode::Preview),
                        DocKind::Form if e.is_http() => Some(Mode::Form),
                        DocKind::Edit => Some(Mode::Edit),
                        _ => None,
                    };
                    if let Some(m) = wanted {
                        e.mode = m;
                    }
                }
            }
        }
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
                if let Some(p) = path {
                    self.delete_entry(&p);
                }
            }
            7..=9 => self.clipboard_menu_action(target, id),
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
        self.renaming = Some(Renaming { path: path.to_path_buf(), name, sel_all: true });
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
        let name = r.name.trim().to_string();
        let old = r.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() || name == old {
            return;
        }
        // L'editor su quel file salva (o scarta) prima del cambio di nome.
        if self.editor.as_ref().is_some_and(|e| e.path == r.path) && !self.confirm_discard() {
            return;
        }
        match self.tree.rename(&r.path, &name) {
            Ok(target) => {
                if let Some(e) = self.editor.as_mut().filter(|e| e.path == r.path) {
                    e.path = target.clone();
                }
                if let Some(v) = self.image.as_mut().filter(|v| v.path == r.path) {
                    v.path = target.clone();
                }
                if let Some(v) = self.diff.as_mut().filter(|v| v.path == r.path) {
                    v.path = target;
                }
            }
            Err(err) => {
                message(self.win, self.theme, &err, MessageKind::Warning);
            }
        }
    }

    fn delete_entry(&mut self, path: &Path) {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
        let q = if path.is_dir() {
            crate::entity::i18n::fill("Eliminare definitivamente la cartella «{}»\ne tutto quello che contiene?", &[&name])
        } else {
            crate::entity::i18n::fill("Eliminare definitivamente «{}»?", &[&name])
        };
        if message(self.win, self.theme, &q, MessageKind::YesNo) != Answer::Yes {
            return;
        }
        // L'editor su un file che sta per sparire salva (o scarta) prima.
        let open_inside = self.editor.as_ref().is_some_and(|e| e.path == path || e.path.starts_with(path))
            || self.image.as_ref().is_some_and(|v| v.path == path || v.path.starts_with(path))
            || self.diff.as_ref().is_some_and(|v| v.path == path || v.path.starts_with(path));
        if open_inside && !self.confirm_discard() {
            return;
        }
        match self.tree.delete(path) {
            Ok(()) => {
                if open_inside {
                    self.editor = None;
                    self.image = None;
                    self.diff = None;
                    self.blur();
                    self.drag = Drag::None;
                }
            }
            Err(err) => {
                message(self.win, self.theme, &err, MessageKind::Warning);
            }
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
        Rect::new(c.x + c.w - 30.0, c.y + 4.0 + (panel_header_h() - PANEL_HEADER_H) / 2.0, 24.0, 22.0)
    }

    /// Identificativo dell'elemento sotto il punto (cambia → ridisegno per l'effetto hover).
    fn hover_key_at(&self, x: f32, y: f32) -> u32 {
        if !self.visible || !self.own(x, y) {
            return 0;
        }
        if let Some(i) = self.row_at(x, y) {
            return 10_000 + i as u32;
        }
        if self.refresh_button().contains(x, y) {
            return 2;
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
        if let Some(k) = self.schema_hover_key(x, y) {
            return k;
        }
        if let (Some(e), Some(r)) = (&self.editor, self.editor_rect()) {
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
                    };
            }
            let near = |t: Option<Rect>| t.is_some_and(|t| Rect::new(t.x - 4.0, t.y - 4.0, t.w + 8.0, t.h + 8.0).contains(x, y));
            if near(e.geo.vthumb) {
                return 3;
            }
            if near(e.geo.hthumb) {
                return 4;
            }
            if e.mode == Mode::Form
                && r.contains(x, y)
                && let Some(f) = e.form.as_deref()
            {
                return 1_000_000 + f.hover_key(x, y);
            }
        }
        if let (Some(v), Some(r)) = (&self.image, self.editor_rect()) && v.button_at(r, x, y).is_some() {
            return 100 + 11;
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
        if matches!(self.drag, Drag::Resize { .. }) || self.grip().is_some_and(|g| g.contains(x, y)) {
            return Some(CursorKind::SizeWE);
        }
        if !self.own(x, y) && self.drag != Drag::Schema {
            return None;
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
            if let Some(p) = e.sql.as_deref()
                && p.contains(x, y)
            {
                return Some(if p.clickable(x, y) { CursorKind::Hand } else { CursorKind::Arrow });
            }
            if e.button_at(r, x, y).is_some() {
                return Some(CursorKind::Hand);
            }
            if e.over_text(x, y) || e.over_find_field(x, y) {
                return Some(CursorKind::IBeam);
            }
            if e.mode == Mode::Form
                && let Some(f) = e.form.as_deref()
            {
                return Some(f.cursor_at(x, y));
            }
            return Some(CursorKind::Arrow);
        }
        if let (Some(v), Some(r)) = (&self.image, self.editor_rect()) && r.contains(x, y) {
            return Some(if v.button_at(r, x, y).is_some() { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if let (Some(v), Some(r)) = (&self.diff, self.editor_rect()) && r.contains(x, y) {
            return Some(if v.button_at(r, x, y).is_some() { CursorKind::Hand } else { CursorKind::Arrow });
        }
        let git_hit = self.git.as_ref().is_some_and(|g| g.hit(self.git_rect(), x, y).is_some());
        let session_hit = self.sessions.hit(self.sessions_rect(), x, y).is_some();
        if self.row_at(x, y).is_some() || self.refresh_button().contains(x, y) || git_hit || session_hit {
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
        if let Some(tip) = self.schema_tooltip(x, y) {
            return Some(tip);
        }
        if let Some(r) = self.editor_rect().filter(|r| r.contains(x, y)) {
            if let Some(e) = &self.editor {
                if let Some((rect, text)) = e.sql.as_deref().and_then(|p| p.tooltip_at(x, y)) {
                    return Some((rect, tr(text).into()));
                }
                let Some((b, rect)) = e.button_rect_at(r, x, y) else {
                    // Modulo dell'API explorer: i suoi pulsanti.
                    return e.form.as_deref().filter(|_| e.mode == Mode::Form).and_then(|f| f.tooltip_at(x, y)).map(|(r, t)| (r, t.into()));
                };
                let text = match b {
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
                };
                return Some((rect, tr(text).into()));
            }
            if let Some((_, rect)) = self.image.as_ref().and_then(|v| v.button_rect_at(r, x, y)) {
                return Some((rect, tr("Chiudi l'immagine").into()));
            }
            if let Some((_, rect)) = self.diff.as_ref().and_then(|v| v.button_rect_at(r, x, y)) {
                return Some((rect, tr("Chiudi il diff").into()));
            }
            return None;
        }
        if let Some(tip) = self.sessions.tooltip_at(self.sessions_rect(), x, y) {
            return Some(tip);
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
        // Un click sulla riga in linea la mantiene; fuori dalla riga la annulla (Invio conferma).
        if self.inline_row_rect().is_some_and(|r| r.contains(x, y)) {
            if let Some(r) = &mut self.renaming {
                r.sel_all = false;
            }
            return true;
        }
        self.creating = None;
        self.renaming = None;
        self.tree_focus = false;
        if let (Some(g), Some(er)) = (self.grip(), self.panel_rect()) && g.contains(x, y) {
            self.drag = Drag::Resize { x0: x, w0: er.w };
            self.capture();
            return true;
        }
        if !self.own(x, y) {
            // Click sui terminali o sulle colonne laterali: la tastiera torna ai terminali.
            self.blur();
            return false;
        }
        if self.sql_hooks_click(x, y) {
            return true;
        }
        if let Some(er) = self.editor_rect().filter(|r| r.contains(x, y)) {
            return self.click_editor(er, x, y);
        }
        if self.refresh_button().contains(x, y) {
            self.tree.refresh();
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
            self.sel = Some(self.tree.entries[i].path.clone());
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
            self.sel = None;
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
        if let Some(v) = &self.image {
            if v.button_at(er, x, y) == Some(Btn::Close) {
                self.close();
            } else {
                self.focus = true;
            }
            return true;
        }
        let ui = self.ui();
        let Some(e) = self.editor.as_mut() else { return true };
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
        if !e.editing() || !e.geo.text.contains(x, y) {
            return true;
        }
        let g = e.geo;
        let right = g.text.x + g.text.w;
        let bottom = g.text.y + g.text.h;
        if x >= right - 12.0 && g.max_y > 0.0 {
            // Scrollbar verticale: sul pollice si trascina, sulla guida salta lì.
            let t = g.vthumb.unwrap_or(editor::zero());
            let off = if y >= t.y && y <= t.y + t.h { y - t.y } else { t.h / 2.0 };
            e.drag_thumb(true, y - off);
            self.drag = Drag::Thumb { v: true, off };
            self.capture();
            return true;
        }
        if y >= bottom - 12.0 && g.max_x > 0.0 && x > g.text.x + g.gutter {
            let t = g.hthumb.unwrap_or(editor::zero());
            let off = if x >= t.x && x <= t.x + t.w { x - t.x } else { t.w / 2.0 };
            e.drag_thumb(false, x - off);
            self.drag = Drag::Thumb { v: false, off };
            self.capture();
            return true;
        }
        let p = e.pos_at(x, y);
        e.buf.goal = None;
        e.buf.move_to(p, mods().shift);
        self.drag = Drag::Select;
        self.capture();
        true
    }

    /// Doppio click: seleziona la parola nell'editor. Restituisce true se il punto è del pannello.
    pub fn double_click(&mut self, x: f32, y: f32) -> bool {
        if !self.visible || !self.own(x, y) {
            return false;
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
                Some(false)
            }
            Drag::Thumb { v, off } => {
                let e = self.editor.as_mut()?;
                e.drag_thumb(v, if v { y - off } else { x - off });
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
            Drag::Row => self.row_drag_move(x, y),
            Drag::None => {
                let k = self.hover_key_at(x, y);
                if k == self.hover_key {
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
        std::mem::replace(&mut self.hover_key, 0) != 0
    }

    /// Fine trascinamento. `Some(true)` = larghezza cambiata o file aperto (salvare la config e
    /// relayout).
    pub fn mouse_up(&mut self) -> Option<bool> {
        let d = std::mem::replace(&mut self.drag, Drag::None);
        if d == Drag::None {
            return None;
        }
        let opened = d == Drag::Row && self.finish_row_drag();
        if let Some(f) = self.editor.as_mut().and_then(|e| e.form.as_deref_mut()) {
            f.mouse_up();
        }
        if let Some(p) = self.editor.as_mut().and_then(|e| e.sql.as_deref_mut()) {
            p.mouse_up();
        }
        self.schema.end_drag();
        if let Some(w) = self.win {
            w.release_mouse();
        }
        Some(opened || matches!(d, Drag::Resize { .. }))
    }

    /// Rotella (coordinate client in DIP). Restituisce true se l'ha gestita.
    pub fn wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.visible || !self.own(x, y) {
            return false;
        }
        if self.schema_wheel(x, y, delta) {
            return true;
        }
        if self.editor_rect().is_some_and(|r| r.contains(x, y)) {
            if let Some(v) = &mut self.image {
                v.wheel(delta, mods().shift);
                return true;
            }
            if let Some(v) = &mut self.diff {
                v.wheel(delta, mods().shift);
                return true;
            }
            if let Some(e) = &mut self.editor {
                let shift = mods().shift;
                if e.sql.as_deref_mut().is_some_and(|p| p.wheel(x, y, delta, shift)) {
                    return true;
                }
                e.wheel(x, y, delta, shift);
            }
            return true;
        }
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
        // Rinomina in linea: Invio conferma, Esc annulla, Backspace cancella (il nome iniziale
        // è selezionato: il primo carattere lo sostituisce, frecce/Home/Fine tolgono la selezione).
        if self.renaming.is_some() {
            match vk {
                0x0D => self.commit_rename_entry(),
                0x1B => self.renaming = None,
                0x08 => {
                    if let Some(r) = &mut self.renaming {
                        if r.sel_all {
                            r.name.clear();
                            r.sel_all = false;
                        } else {
                            r.name.pop();
                        }
                    }
                }
                0x23..=0x28 => {
                    if let Some(r) = &mut self.renaming {
                        r.sel_all = false;
                    }
                }
                // Gli altri tasti producono un WM_CHAR: non va scartato.
                _ => return Some(false),
            }
            return Some(true);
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
        let m = mods();
        // Lista del completamento SQL aperta: frecce, Tab/Invio, Esc.
        if let Some(r) = self.completion_key(vk, m.ctrl || m.alt) {
            return r;
        }
        let out = if let Some(v) = &mut self.image {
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
            match e.form_parts() {
                Some((form, buf)) => form.key(vk, m.ctrl, m.shift, m.alt, buf),
                None => e.key(vk, m.ctrl, m.shift, m.alt),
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
                let form = e.form.get_or_insert_with(|| Box::new(api_form::ApiForm::new(&path, root.as_deref())));
                form.select(&e.buf, i);
                form.send(&mut e.buf);
                Some(true)
            }
        }
    }

    /// Unità UTF-16 di `WM_CHAR`. Restituisce true se l'ha presa l'editor.
    pub fn char_unit(&mut self, unit: u16) -> bool {
        // Rinomina in linea: scrivere sostituisce il nome selezionato.
        if let Some(r) = &mut self.renaming {
            if let Some(ch) = char::from_u32(unit as u32)
                && !ch.is_control()
            {
                if r.sel_all {
                    r.name.clear();
                    r.sel_all = false;
                }
                r.name.push(ch);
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
        // Nel visualizzatore di immagini e nel diff i caratteri non hanno destinazione.
        if self.image.is_some() || self.diff.is_some() {
            return true;
        }
        if let Some(e) = &mut self.editor {
            if let Some(p) = e.sql.as_deref_mut()
                && p.grid_focus
            {
                p.char_unit(unit);
                return true;
            }
            match e.form_parts() {
                Some((form, _)) => form.char_unit(unit),
                None => e.char_unit(unit),
            }
        }
        self.completion_after_char(unit);
        true
    }

    // ---------- file ----------

    /// Chiede se salvare le modifiche. false = l'utente ha annullato.
    pub fn confirm_discard(&mut self) -> bool {
        let Some(e) = &mut self.editor else { return true };
        e.commit_form();
        if !e.modified() {
            return true;
        }
        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = crate::entity::i18n::fill("«{}» è stato modificato.\n\nSalvare le modifiche?", &[&name]);
        let r = message(self.win, self.theme, &text, MessageKind::YesNoCancel);
        if r == Answer::Cancel {
            return false;
        }
        if r == Answer::Yes && let Err(err) = e.save() {
            message(self.win, self.theme, &err, MessageKind::Error);
            return false;
        }
        true
    }

    fn open(&mut self, path: &Path) {
        // Immagini: visualizzatore al posto dell'editor.
        if image::is_image(path) {
            if self.image.as_ref().is_some_and(|v| v.path == path) {
                self.focus = true;
                return;
            }
            if !self.confirm_discard() {
                return;
            }
            self.editor = None;
            self.diff = None;
            self.image = Some(ImageViewer::open(path));
            self.focus = true;
            self.drag = Drag::None;
            return;
        }
        if self.editor.as_ref().is_some_and(|e| e.path == path) {
            self.focus = true;
            return;
        }
        if !self.confirm_discard() {
            return;
        }
        match Editor::open(path) {
            Ok(mut e) => {
                e.root = Some(self.tree.root.clone()).filter(|r| !r.as_os_str().is_empty());
                self.image = None;
                self.diff = None;
                self.editor = Some(e);
                self.focus = true;
                self.drag = Drag::None;
            }
            Err(err) => {
                message(self.win, self.theme, &err, MessageKind::Warning);
            }
        }
    }

    /// Vista diff di un file toccato (click sulla sezione MODIFICHE): sola lettura, al posto
    /// dell'editor. Un click sull'albero apre invece il file normale.
    fn open_diff(&mut self, path: &Path) {
        if !self.confirm_discard() {
            return;
        }
        self.editor = None;
        self.image = None;
        self.diff = Some(DiffView::open(path));
        self.focus = true;
        self.drag = Drag::None;
    }

    fn close(&mut self) {
        if !self.confirm_discard() {
            return;
        }
        self.editor = None;
        self.image = None;
        self.diff = None;
        self.blur();
        self.drag = Drag::None;
    }

    fn save(&mut self) {
        let Some(e) = &mut self.editor else { return };
        if let Err(err) = e.save() {
            message(self.win, self.theme, &err, MessageKind::Error);
        }
    }

    // ---------- disegno ----------

    /// Disegna le aree dell'explorer: editor/anteprima (lo zoom cambia solo il font del
    /// contenuto), albero dei file in basso nella colonna sinistra e sezione git in fondo alla
    /// colonna destra.
    pub fn draw(&mut self, d: &mut Draw, t: &'static Theme) {
        if !self.visible {
            self.update_caret();
            return;
        }
        self.theme = t;
        let hover = self.hover;
        let focused = self.focus;
        if let (Some(er), Some(panel)) = (self.editor_rect(), self.panel_rect()) {
            if let Some(e) = &mut self.editor {
                e.draw(d, er, t, focused, hover, self.zoom);
                if let Some((bar, results, _)) = e.sql_rects(er)
                    && let Some(p) = e.sql.as_deref_mut()
                {
                    p.draw_mark(d, &e.buf, &e.geo, (e.scroll_x, e.scroll_y), t);
                    // A destra della barra il pulsante dell'explorer del database.
                    p.draw_bar(d, sql_schema::SchemaView::bar_rest(bar), t, hover, &self.sql_cfg);
                    p.draw_results(d, results, t, hover, focused);
                }
            }
            self.draw_schema(d, t);
            let er = panel;
            if let Some(v) = &mut self.image {
                v.draw(d, er, t, self.zoom, focused, hover);
            }
            if let Some(v) = &mut self.diff {
                v.draw(d, er, t, self.zoom, focused, hover);
            }
            // Bordo destro, con il grip per il trascinamento (si evidenzia durante il resize).
            let resizing = matches!(self.drag, Drag::Resize { .. }) || self.grip().is_some_and(|g| hover.is_some_and(|(x, y)| g.contains(x, y)));
            d.fill(er.x + er.w - 1.0, er.y, 1.0, er.h, hex(t.surface));
            if resizing {
                d.fill(er.x + er.w - 1.0, er.y, 3.0, er.h, hex(t.accent));
            }
        }
        self.draw_tree(d, t);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        self.sessions.draw(d, t, self.sessions_rect(), self.hover, now);
        if let Some(g) = &self.git {
            let sel = self.document_path();
            git_section::draw_git_section(d, t, self.git_rect(), g, sel.as_deref(), self.hover);
        }
        self.draw_completion(d, t);
        self.update_caret();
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
        d.fill(c.x, c.y, c.w, c.h, hex(t.mantle));
        d.fill(c.x + c.w - 1.0, c.y, 1.0, c.h, hex(t.surface));
        let root = self.tree.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.tree.root.display().to_string());
        d.etext(&format!("{} · {}", crate::entity::i18n::tr("FILE"), root.to_uppercase()), c.x + 12.0, c.y + es(8.0), c.w - 46.0, es(20.0), hex(t.muted));
        let rb = self.refresh_button();
        if hover.is_some_and(|(x, y)| rb.contains(x, y)) {
            d.fill(rb.x, rb.y, rb.w, rb.h, hex(t.surface));
        }
        d.icon("⟳", rb.x + 6.0, rb.y + 2.0, rb.w, rb.h, hex(t.muted));
        let l = self.list_rect();
        d.push_clip(l.x, l.y, l.w, l.h);
        if let Some(err) = &self.tree.error {
            d.etext(err, c.x + 12.0, l.y + es(4.0), c.w - 24.0, es(20.0), hex(t.muted));
        } else if self.tree.entries.is_empty() {
            d.etext("(cartella vuota)", c.x + 12.0, l.y + es(4.0), c.w - 24.0, es(20.0), hex(t.muted));
        }
        let open = self.document_path();
        let hovered_row = hover.and_then(|(x, y)| self.row_at(x, y));
        // Trascinamento di una voce: cartella di destinazione evidenziata (la radice: contorno dell'elenco).
        let drop_target = self.row_drag.as_ref().filter(|r| r.active).and_then(|r| r.target.as_deref());
        if drop_target.is_some_and(|dt| rules_same(dt, &self.tree.root)) {
            d.outline(l.x + 1.0, l.y, l.w - 2.0, l.h, hex(t.accent), 1.0);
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
            // Riga in rinomina: campo con il nome (selezionato all'apertura).
            if let Some(r) = ren && r.path == e.path {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.bg));
                let x = c.x + 10.0 + e.depth as f32 * es(14.0);
                if e.dir {
                    d.icon(if e.expanded { "▾" } else { "▸" }, x, y + es(3.0), es(14.0), row_h(), hex(t.muted));
                }
                let fx = x + es(14.0);
                let fw = (c.x + c.w - 8.0 - fx).max(20.0);
                d.fill(fx, y + 1.0, fw, row_h() - 2.0, hex(t.surface));
                d.outline(fx, y + 1.0, fw, row_h() - 2.0, hex(t.accent), 1.0);
                d.push_clip(fx + 2.0, y, fw - 4.0, row_h());
                let tw = d.r.etext_width(&r.name);
                if r.sel_all {
                    d.fill(fx + 4.0, y + es(3.0), (tw + 3.0).min(fw - 8.0), row_h() - es(6.0), hex(t.accent).with_alpha(0.35));
                } else {
                    d.fill((fx + 4.0 + tw).min(fx + fw - 2.0), y + es(4.0), 1.5, row_h() - es(8.0), hex(t.accent));
                }
                d.etext(&r.name, fx + 4.0, y + es(3.0), fw - 8.0, row_h(), hex(t.fg));
                d.pop_clip();
                continue;
            }
            let drop_hi = drop_target.is_some_and(|dt| dt == e.path.as_path());
            if drop_hi {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.accent).with_alpha(0.25));
                d.outline(c.x + 1.0, y, c.w - 2.0, row_h(), hex(t.accent), 1.0);
            } else if open.as_ref() == Some(&e.path) {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.surface));
                d.fill(c.x + 1.0, y, 3.0, row_h(), hex(t.accent));
            } else if self.tree_focus && self.sel.as_ref() == Some(&e.path) {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.surface).with_alpha(0.7));
            } else if hovered_row == Some(row) {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.surface).with_alpha(0.5));
            }
            let x = c.x + 10.0 + e.depth as f32 * es(14.0);
            if e.dir {
                d.icon(if e.expanded { "▾" } else { "▸" }, x, y + es(3.0), es(14.0), row_h(), hex(t.muted));
            }
            let mut name_color = if e.dir { hex(t.fg) } else { hex(t.fg).with_alpha(0.85) };
            // Marcatori git (lettera o pallino a destra) e colore del nome.
            let mut right = c.x + c.w - 8.0;
            if let Some(m) = self.git.as_ref().and_then(|g| g.mark(&e.path, e.dir)) {
                if let Some(col) = git_section::draw_mark(d, t, m, c.x + c.w - 4.0, y, row_h()) {
                    name_color = col;
                }
                right -= es(16.0);
            }
            d.etext(&e.name, x + es(14.0), y + es(3.0), (right - x - es(14.0)).max(0.0), row_h(), name_color);
        }
        // Riga di creazione (campo da compilare al posto del popup).
        if let (Some(cr), Some(i)) = (cre, ins) {
            let y = l.y + (i as f32 - self.tree.scroll as f32) * row_h();
            if y + row_h() > l.y && y < l.y + l.h {
                d.fill(c.x + 1.0, y, c.w - 1.0, row_h(), hex(t.bg));
                let x = c.x + 10.0 + cr.depth as f32 * es(14.0);
                if cr.folder {
                    d.icon("▸", x, y + es(3.0), es(14.0), row_h(), hex(t.muted));
                }
                let fx = x + es(14.0);
                let fw = (c.x + c.w - 8.0 - fx).max(20.0);
                d.fill(fx, y + 1.0, fw, row_h() - 2.0, hex(t.surface));
                d.outline(fx, y + 1.0, fw, row_h() - 2.0, hex(t.accent), 1.0);
                d.push_clip(fx + 2.0, y, fw - 4.0, row_h());
                d.etext(&cr.name, fx + 4.0, y + es(3.0), fw - 8.0, row_h(), hex(t.fg));
                let tw = d.r.etext_width(&cr.name);
                d.fill((fx + 4.0 + tw).min(fx + fw - 2.0), y + es(4.0), 1.5, row_h() - es(8.0), hex(t.accent));
                d.pop_clip();
            }
        }
        // Barra di scorrimento sottile.
        let n = self.tree.entries.len();
        if n > rows {
            let track = l.h;
            let h = (track * rows as f32 / n as f32).max(16.0);
            let y = l.y + (track - h) * self.tree.scroll as f32 / (n - rows) as f32;
            d.fill(c.x + c.w - 5.0, y, 3.0, h, hex(t.muted).with_alpha(0.35));
        }
        d.pop_clip();
        d.pop_clip();
    }

    /// Caret di sistema invisibile alla posizione del cursore dell'editor: l'IME apre lì la
    /// finestra di composizione.
    fn update_caret(&mut self) {
        let want = if self.focus_editor() { self.editor.as_ref().and_then(|e| e.caret_point()) } else { None };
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
