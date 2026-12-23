//! Agganci dell'explorer per le risorse del database (`sql_schema.rs`), l'analisi delle sessioni
//! (`sql_sessions_view.rs`) e il completamento dei nomi (`sql_complete.rs`) nei file `.sql`: qui
//! tutto ciò che tocca editor, menu e mouse dell'[`Explorer`], così `mod.rs` chiama solo un
//! metodo per evento.

use super::sql_complete::{Accept, Key, Popup};
use super::sql_schema::{Action, MENU_BASE, SchemaView, load_quiet, monitor_quiet};
use super::sql_sessions_view::{self, Action as SessAction, MENU_BASE as SESS_MENU_BASE};
use super::{Drag, Explorer};
use crate::boundary::system::sql::catalog;
use crate::boundary::ui::header::CursorKind;
use crate::entity::layout::Rect;
use crate::entity::sql::{Engine, Script, SqlConnection};
use crate::entity::sql_catalog::{Catalog, Wanted};
use crate::entity::sql_sessions::{KillKind, kill_confirm_prompt, supports_sessions};
use crate::entity::text::buffer::{Kind as EditKind, Pos};
use std::borrow::Cow;
use std::sync::Arc;

/// Tasti che spostano il cursore senza scrivere: chiudono la lista del completamento.
fn moves_caret(vk: u16) -> bool {
    matches!(vk, 0x23 | 0x24 | 0x25 | 0x27 | 0x2D | 0x2E)
}

impl Explorer {
    /// Connessione scelta nella barra SQL del file aperto.
    fn sql_conn_name(&self) -> Option<String> {
        self.editor.as_ref()?.sql.as_deref()?.conn.clone()
    }

    fn active_sql_conn(&self) -> Option<SqlConnection> {
        let name = self.sql_conn_name()?;
        self.sql_cfg.find(&name).cloned()
    }

    /// Il pulsante «Analisi delle sessioni» è abilitato quando nessuna connessione è ancora scelta
    /// (così aprendo il pannello guida la scelta) oppure quando il motore espone sessioni server.
    fn sessions_btn_enabled(&self) -> bool {
        self.active_sql_conn().is_none_or(|c| supports_sessions(c.engine()))
    }

    /// Colonna destra del foglio `.sql`: ospita in alternativa esclusiva le risorse del database
    /// (`SchemaView`) oppure l'analisi delle sessioni (`SqlSessionsView`).
    pub(super) fn schema_rect(&self) -> Option<Rect> {
        // Il gruppo non attivo del pannello diviso non ha l'explorer del database accanto.
        if self.drawing_other || self.in_float {
            return None;
        }
        self.editor.as_ref()?.sql.as_ref()?;
        let doc = self.doc_rect()?;
        if self.sql_sessions.visible {
            self.sql_sessions.strip(doc)
        } else {
            self.schema.strip(doc)
        }
    }

    /// Pulsante «Mostra o nascondi le risorse del database» nella barra SQL.
    fn schema_toggle(&self) -> Option<Rect> {
        if self.in_float {
            return None;
        }
        let er = self.editor_rect()?;
        let (bar, _, _) = self.editor.as_ref()?.sql_rects(er)?;
        Some(SchemaView::toggle_rect(bar))
    }

    /// Pulsante «Mostra o nascondi l'analisi delle sessioni» subito a destra di quello delle risorse.
    fn sessions_toggle(&self) -> Option<Rect> {
        if self.in_float {
            return None;
        }
        let er = self.editor_rect()?;
        let (bar, _, _) = self.editor.as_ref()?.sql_rects(er)?;
        Some(SchemaView::sessions_toggle_rect(bar))
    }

    fn in_schema(&self, x: f32, y: f32) -> bool {
        !self.sql_sessions.visible && self.schema_rect().is_some() && self.schema.contains(x, y)
    }

    fn in_sessions(&self, x: f32, y: f32) -> bool {
        self.sql_sessions.visible && self.schema_rect().is_some() && self.sql_sessions.contains(x, y)
    }

    fn schema_autoload(&mut self) {
        if let Some(name) = self.sql_conn_name() {
            self.schema.autoload(&name, &self.sql_cfg);
        }
    }

    /// Periodo di auto-refresh delle sessioni SQL (attivo solo con editor `.sql` visibile e
    /// pannello Sessioni aperto).
    pub fn sql_sessions_poll_ms(&self) -> Option<u32> {
        if !self.visible || self.editor.as_ref().and_then(|e| e.sql.as_ref()).is_none() {
            return None;
        }
        self.sql_sessions.poll_ms()
    }

    /// Scatto del timer di auto-refresh: aggiorna silenziosamente il quadro principale delle
    /// sessioni senza aprire finestre modali di password.
    pub fn on_sql_sessions_tick(&mut self) -> bool {
        if self.sql_sessions_poll_ms().is_none() {
            return false;
        }
        let Some(conn) = self.active_sql_conn() else { return false };
        if !supports_sessions(conn.engine()) || !monitor_quiet(&conn) {
            return false;
        }
        self.sql_sessions.request_main(&conn, &self.sql_cfg, None);
        true
    }

    /// Risultati del worker delle sessioni arrivati (`Wake::Sql`).
    pub(super) fn sql_sessions_arrived(&mut self) {
        if !self.sql_sessions.visible {
            return;
        }
        let conn = self.active_sql_conn();
        let cfg = self.sql_cfg.clone();
        self.sql_sessions.sync_connection(conn.as_ref(), &cfg);
    }

    /// Click sinistro: lista del completamento, pulsanti della barra SQL, colonna destra attiva.
    /// True se l'ha gestito.
    pub(super) fn sql_hooks_click(&mut self, x: f32, y: f32) -> bool {
        if self.complete.as_mut().is_some_and(|p| p.click(x, y)) {
            let mut reopen = false;
            if let (Some(p), Some(e)) = (self.complete.take(), self.editor.as_mut()) {
                reopen = p.accept(e) == Accept::Reopen;
            }
            self.complete_wait = None;
            self.focus = true;
            if reopen {
                self.refresh_completion();
            }
            return true;
        }
        self.close_completion();
        if !self.in_schema(x, y) {
            self.schema.cancel_filter();
        }
        if !self.in_sessions(x, y) {
            self.sql_sessions.cancel_editing();
        }
        // Pulsante 1: Risorse del database (esclusivo rispetto ad Analisi delle sessioni).
        if self.schema_toggle().is_some_and(|r| r.contains(x, y)) {
            self.schema.toggle();
            if self.schema.visible {
                self.sql_sessions.hide();
                self.schema_autoload();
            }
            return true;
        }
        // Pulsante 2: Analisi delle sessioni (esclusivo rispetto a Risorse del database).
        if self.sessions_toggle().is_some_and(|r| r.contains(x, y)) {
            if !self.sessions_btn_enabled() {
                return true;
            }
            if self.sql_sessions.visible {
                self.sql_sessions.hide();
            } else {
                self.schema.hide();
                self.sql_sessions.visible = true;
                if let Some(conn) = self.active_sql_conn() {
                    let ask = self.win.map(|w| (w, self.theme));
                    let cfg = self.sql_cfg.clone();
                    self.sql_sessions.request_main(&conn, &cfg, ask);
                }
            }
            return true;
        }
        if self.in_sessions(x, y) {
            let a = self.sql_sessions.mouse_down(x, y);
            if self.sql_sessions.filtering() {
                self.focus = true;
            }
            self.sessions_action(a);
            return true;
        }
        if !self.in_schema(x, y) {
            return false;
        }
        let a = self.schema.mouse_down(x, y);
        self.schema_action(a);
        true
    }

    /// Doppio click nella colonna destra attiva.
    pub(super) fn schema_double_click(&mut self, x: f32, y: f32) -> bool {
        if self.in_sessions(x, y) {
            let a = self.sql_sessions.double_click(x, y);
            self.sessions_action(a);
            return true;
        }
        if !self.in_schema(x, y) {
            return false;
        }
        let a = self.schema.double_click(x, y);
        self.schema_action(a);
        true
    }

    /// Tasto destro sulla colonna destra attiva: prepara il menu (lo apre `App` con
    /// [`Explorer::take_menu`], le voci tornano a [`Explorer::form_menu`]).
    pub fn schema_context(&mut self, x: f32, y: f32) -> bool {
        if !self.visible {
            return false;
        }
        if self.in_sessions(x, y) {
            if let Some(m) = self.sql_sessions.context_menu(x, y) {
                self.menu = Some((m, x, y));
            }
            return true;
        }
        if !self.in_schema(x, y) {
            return false;
        }
        if let Some(m) = self.schema.context_menu(x, y) {
            self.menu = Some((m, x, y));
        }
        true
    }

    /// Voce del menu della colonna destra (false se l'id non appartiene né a Risorse né a Sessioni).
    pub(super) fn schema_menu(&mut self, id: u32) -> bool {
        if (SESS_MENU_BASE..SESS_MENU_BASE + 100).contains(&id) {
            let a = self.sql_sessions.menu_chosen(id);
            self.sessions_action(a);
            return true;
        }
        if !(MENU_BASE..MENU_BASE + 100).contains(&id) {
            return false;
        }
        let a = self.schema.menu_chosen(id);
        self.schema_action(a);
        true
    }

    fn sessions_action(&mut self, a: SessAction) {
        let tr = crate::entity::i18n::tr;
        match a {
            SessAction::None => {}
            SessAction::Capture => {
                self.drag = Drag::SqlSessions;
                self.capture();
            }
            SessAction::Close => self.sql_sessions.hide(),
            SessAction::Refresh => {
                let Some(conn) = self.active_sql_conn() else { return };
                let ask = self.win.map(|w| (w, self.theme));
                let cfg = self.sql_cfg.clone();
                self.sql_sessions.request_main(&conn, &cfg, ask);
            }
            SessAction::FetchDetail => {
                let Some(conn) = self.active_sql_conn() else { return };
                let ask = self.win.map(|w| (w, self.theme));
                self.sql_sessions.request_detail(&conn, ask);
            }
            SessAction::InsertSql(sql) => self.schema_action(Action::Insert(sql)),
            SessAction::Menu(m, mx, my) => self.menu = Some((m, mx, my)),
            SessAction::ConfirmKill { row, kind } => {
                let Some(conn) = self.active_sql_conn() else { return };
                let rac = self.sql_sessions.is_rac();
                let Ok((_, text)) = kill_confirm_prompt(conn.engine(), kind, &row, rac) else { return };
                let (title, ok_label) = match kind {
                    KillKind::DisconnectOrCancel => (tr("Disconnetti / Interrompi sessione"), tr("Disconnetti")),
                    KillKind::KillImmediate => (tr("Termina sessione SQL"), tr("Termina")),
                };
                let confirmed = self.win.is_some_and(|w| {
                    w.confirm(title, &text, ok_label, sql_sessions_view::prompt_colors(self.theme))
                });
                if confirmed {
                    let ask = self.win.map(|w| (w, self.theme));
                    self.sql_sessions.execute_kill(&conn, &row, kind, ask);
                }
            }
        }
    }

    fn schema_action(&mut self, a: Action) {
        match a {
            Action::None => {}
            Action::Capture => {
                self.drag = Drag::Schema;
                self.capture();
            }
            Action::Open(branch) => {
                let Some(conn) = self.sql_conn_name().and_then(|n| self.sql_cfg.find(&n).cloned()) else { return };
                let ask = self.win.map(|w| (w, self.theme));
                SchemaView::load(&conn, branch, ask);
            }
            Action::Definition(branch) => {
                let Some(conn) = self.sql_conn_name().and_then(|n| self.sql_cfg.find(&n).cloned()) else { return };
                let Some(path) = self.editor.as_ref().map(|e| e.path.clone()) else { return };
                let ask = self.win.map(|w| (w, self.theme));
                self.def_wait = Some((conn.name.trim().to_string(), path));
                SchemaView::load(&conn, branch, ask);
                // Non chiesta (password non data, connessione chiusa): il motivo arriva subito.
                self.definition_arrived();
            }
            Action::Focus => self.focus = true,
            Action::Refresh => {
                let Some(conn) = self.sql_conn_name().and_then(|n| self.sql_cfg.find(&n).cloned()) else { return };
                let ask = self.win.map(|w| (w, self.theme));
                self.schema.request(&conn, ask);
            }
            Action::Insert(text) => {
                let Some(e) = self.editor.as_mut() else { return };
                e.buf.insert(&text, EditKind::Other);
                e.buf.goal = None;
                e.ensure_visible();
                if let Some(p) = e.sql.as_deref_mut() {
                    p.grid_focus = false;
                }
                self.focus = true;
            }
            Action::Run(sql) => {
                // In fondo al file, selezionata, ed eseguita come selezione.
                let Some(e) = self.editor.as_mut() else { return };
                let b = &mut e.buf;
                let last = b.lines.len() - 1;
                let end = Pos::new(last, b.lines[last].len());
                let sep = if b.lines[last].trim().is_empty() { "" } else { "\n\n" };
                b.edit(end, end, &format!("{sep}{sql};"), EditKind::Other);
                let start = if sep.is_empty() { end } else { Pos::new(last + 2, 0) };
                let n = b.lines.len() - 1;
                b.anchor = start;
                b.cursor = Pos::new(n, b.lines[n].len());
                b.goal = None;
                e.ensure_visible();
                if let Some(p) = e.sql.as_deref_mut() {
                    p.grid_focus = false;
                }
                self.focus = true;
                self.sql_run(false);
            }
        }
    }

    /// Tasto mentre si scrive il filtro di una cartella dell'explorer del database o del pannello
    /// sessioni: `Some` come per [`Explorer::key`] se l'ha gestito, `None` se non si sta scrivendo.
    pub(super) fn schema_filter_key(&mut self, vk: u16) -> Option<bool> {
        if self.sql_sessions.filtering() {
            let Some(a) = self.sql_sessions.filter_key(vk) else { return Some(false) };
            self.sessions_action(a);
            return Some(true);
        }
        if !self.schema.filtering() {
            return None;
        }
        // `None` dal filtro: il carattere arriverà con `WM_CHAR`.
        let Some(a) = self.schema.filter_key(vk) else { return Some(false) };
        self.schema_action(a);
        Some(true)
    }

    /// Definizioni arrivate (`Wake::Sql`): quella chiesta va nell'editor al cursore, se è ancora
    /// aperto lo stesso file; un errore si mostra.
    pub(super) fn definition_arrived(&mut self) {
        let Some(name) = self.sql_conn_name() else { return };
        for (_, res) in catalog::take_definitions(&name) {
            let Some((conn, path)) = self.def_wait.take() else { continue };
            if conn != name || self.editor.as_ref().is_none_or(|e| e.path != path) {
                continue;
            }
            match res {
                Ok(text) => {
                    let mut text = text.trim_end().to_string();
                    text.push('\n');
                    self.schema_action(Action::Insert(text));
                }
                Err(e) => {
                    super::message(self.win, self.theme, &crate::entity::i18n::fill("Definizione non disponibile: {}", &[&e]), crate::boundary::platform::window::MessageKind::Warning);
                }
            }
        }
    }

    pub(super) fn schema_hover_key(&self, x: f32, y: f32) -> Option<u32> {
        if self.schema_toggle().is_some_and(|r| r.contains(x, y)) {
            return Some(3_000_000);
        }
        if self.sessions_toggle().is_some_and(|r| r.contains(x, y)) {
            return Some(3_000_001);
        }
        if self.in_sessions(x, y) {
            return Some(3_500_000 + self.sql_sessions.hover_key(x, y));
        }
        self.in_schema(x, y).then(|| 3_000_002 + self.schema.hover_key(x, y))
    }

    pub(super) fn schema_cursor(&self, x: f32, y: f32) -> Option<CursorKind> {
        if self.drag == Drag::Schema {
            return Some(CursorKind::SizeWE);
        }
        if self.drag == Drag::SqlSessions {
            return Some(self.sql_sessions.cursor_at(x, y));
        }
        if self.schema_toggle().is_some_and(|r| r.contains(x, y)) {
            return Some(CursorKind::Hand);
        }
        if self.sessions_toggle().is_some_and(|r| r.contains(x, y)) {
            return Some(if self.sessions_btn_enabled() { CursorKind::Hand } else { CursorKind::Arrow });
        }
        if self.in_sessions(x, y) {
            return Some(self.sql_sessions.cursor_at(x, y));
        }
        if !self.in_schema(x, y) {
            return None;
        }
        Some(if self.schema.over_edge(x, y) {
            CursorKind::SizeWE
        } else if self.schema.clickable(x, y) {
            CursorKind::Hand
        } else {
            CursorKind::Arrow
        })
    }

    pub(super) fn schema_tooltip(&self, x: f32, y: f32) -> Option<(Rect, Cow<'static, str>)> {
        let tr = crate::entity::i18n::tr;
        if let Some(r) = self.schema_toggle().filter(|r| r.contains(x, y)) {
            return Some((r, tr("Mostra o nascondi le risorse del database").into()));
        }
        if let Some(r) = self.sessions_toggle().filter(|r| r.contains(x, y)) {
            let tip = if self.sessions_btn_enabled() {
                tr("Mostra o nascondi l'analisi delle sessioni")
            } else {
                tr("Analisi delle sessioni non disponibile per questo motore (es. SQLite)")
            };
            return Some((r, tip.into()));
        }
        if self.in_sessions(x, y) {
            return self.sql_sessions.tooltip_at(x, y);
        }
        if !self.in_schema(x, y) {
            return None;
        }
        self.schema.tooltip_at(x, y)
    }

    pub(super) fn schema_wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        self.close_completion();
        if self.in_sessions(x, y) {
            self.sql_sessions.wheel(x, y, delta);
            return true;
        }
        if !self.in_schema(x, y) {
            return false;
        }
        self.schema.wheel(delta);
        true
    }

    /// Disegna la colonna destra attiva (Risorse oppure Sessioni) e i due pulsanti nella barra SQL.
    /// `et` è il tema dell'editor (palette di sintassi delle istruzioni SQL).
    pub(super) fn draw_schema(&mut self, d: &mut crate::boundary::platform::gfx::Draw, t: &crate::entity::theme::Theme, et: &crate::entity::theme::Theme) {
        let bar = self.editor_rect().and_then(|er| self.editor.as_ref()?.sql_rects(er)).map(|(bar, _, _)| bar);
        let Some(bar) = bar else { return };
        if self.sql_sessions.visible {
            if let Some(r) = self.schema_rect() {
                let conn = self.active_sql_conn();
                let cfg = self.sql_cfg.clone();
                self.sql_sessions.draw(d, r, t, et, conn.as_ref(), &cfg, self.hover);
            }
        } else {
            if let Some(name) = self.sql_conn_name() {
                self.schema.prepare(&name, &self.sql_cfg);
            }
            if let Some(r) = self.schema_rect() {
                self.schema_autoload();
                let name = self.sql_conn_name();
                let conn = name.as_deref().and_then(|n| self.sql_cfg.find(n));
                self.schema.draw(d, r, t, conn, self.hover);
            }
        }
        self.schema.draw_toggle(d, bar, t, self.hover);
        SchemaView::draw_sessions_toggle(d, bar, t, self.sql_sessions.visible, self.sessions_btn_enabled(), self.hover);
    }

    // ---------- completamento ----------

    /// Chiude la lista e non aspetta più i dati che l'avrebbero aperta o aggiornata.
    pub(super) fn close_completion(&mut self) {
        self.complete = None;
        self.complete_wait = None;
    }

    /// Tasto con la lista del completamento aperta: `Some(esito)` se l'ha gestito (frecce,
    /// Tab/Invio, Esc), `None` se va all'editor (prima chiude la lista se il tasto sposta il
    /// cursore o ha Ctrl/Alt, o se è Invio senza una scelta fatta con le frecce).
    pub(super) fn completion_key(&mut self, vk: u16, ctrl_or_alt: bool) -> Option<Option<bool>> {
        let Some(p) = self.complete.as_mut() else {
            if vk == 0x1B || moves_caret(vk) {
                self.complete_wait = None;
            }
            return None;
        };
        if ctrl_or_alt {
            self.close_completion();
            return None;
        }
        match p.key(vk) {
            Key::Moved => Some(Some(true)),
            Key::Accept => {
                let p = self.complete.take()?;
                self.complete_wait = None;
                let mut reopen = false;
                if let Some(e) = self.editor.as_mut() {
                    reopen = p.accept(e) == Accept::Reopen;
                }
                if reopen {
                    self.refresh_completion();
                }
                Some(Some(true))
            }
            Key::Close => {
                self.close_completion();
                Some(Some(true))
            }
            Key::Dismiss => {
                self.close_completion();
                None
            }
            Key::Other => {
                if moves_caret(vk) {
                    self.close_completion();
                }
                None
            }
        }
    }

    /// Dopo un tasto gestito dall'editor: Backspace aggiorna la lista aperta.
    pub(super) fn completion_after_key(&mut self, vk: u16) {
        if vk == 0x08 && self.complete.is_some() {
            self.refresh_completion();
        }
    }

    /// Dopo un carattere scritto: lettere, cifre, `_`, `$` e `.` aprono o aggiornano la lista,
    /// gli altri la chiudono.
    pub(super) fn completion_after_char(&mut self, unit: u16) {
        match char::from_u32(unit as u32) {
            Some(c) if c.is_alphanumeric() || c == '_' || c == '$' || c == '.' => self.refresh_completion(),
            Some(_) => self.close_completion(),
            None => {}
        }
    }

    /// Dati arrivati (`Wake::Sql`): se la lista li aspettava e il cursore è ancora lì, si ricalcola.
    pub(super) fn completion_arrived(&mut self) {
        let Some((pos, cat)) = &self.complete_wait else { return };
        if self.editor.as_ref().is_none_or(|e| e.buf.cursor != *pos) {
            self.complete_wait = None;
            return;
        }
        let now = self.sql_conn_name().and_then(|n| catalog::ready(&n));
        if now.is_none_or(|c| Arc::ptr_eq(&c, cat)) {
            return;
        }
        let old = self.complete.take();
        self.refresh_completion();
        if let (Some(p), Some(old)) = (self.complete.as_mut(), &old) {
            p.keep_selection(old);
        }
    }

    /// Senza connessione, o con il catalogo non ancora letto, solo parole chiave e funzioni (del
    /// dialetto della connessione scelta, se c'è).
    pub(super) fn refresh_completion(&mut self) {
        self.close_completion();
        let Some(e) = self.editor.as_ref() else { return };
        // Nel «Prima» del Prompt Cleaner si completano i template (#221) e i termini della
        // sessione (#171), con i template prima.
        if e.prompt.is_some() {
            self.complete = Popup::prompt(e);
            return;
        }
        let Some(panel) = e.sql.as_deref() else { return };
        if panel.grid_focus {
            return;
        }
        let conn = panel.conn.as_deref().and_then(|n| self.sql_cfg.find(n));
        let ready = panel.conn.as_deref().and_then(catalog::ready);
        let cat = match &ready {
            Some(c) => c.clone(),
            None => Arc::new(Catalog { engine: conn.map_or(Engine::Generic, |c| c.engine()), ..Default::default() }),
        };
        let quote = conn.map_or(('"', '"'), |c| c.profile().quote);
        let script = conn.map_or(Script::Plain, |c| c.engine().script());
        let mut wanted = Wanted::default();
        self.complete = Popup::compute(e, &cat, quote, script, &mut wanted);
        // Tabelle o colonne che servono e non sono ancora lette: si chiedono solo quelle (se non c'è
        // da chiedere la password), e la lista si aggiorna quando arrivano.
        let (Some(conn), Some(cat)) = (conn, ready) else { return };
        let asked = !wanted.unread.is_empty() && load_quiet(conn, wanted.unread);
        if asked || wanted.loading {
            self.complete_wait = Some((e.buf.cursor, cat));
        }
    }

    pub(super) fn draw_completion(&mut self, d: &mut crate::boundary::platform::gfx::Draw, t: &crate::entity::theme::Theme) {
        if !self.focus {
            return;
        }
        let bounds = Rect::new(0.0, self.cols.top, self.client_w, (self.cols.bottom - self.cols.top).max(0.0));
        if let (Some(p), Some(e)) = (self.complete.as_mut(), self.editor.as_ref()) {
            p.draw(d, t, bounds, e);
        }
    }
}
