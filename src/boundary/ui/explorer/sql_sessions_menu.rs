//! Menu a tendina (aggiornamento automatico, raggruppamento) e menu contestuale della vista
//! «Analisi delle sessioni», con le copie negli appunti e l'esportazione TSV della vista
//! corrente. Geometria, mouse e disegno stanno in `sql_sessions_view.rs` e
//! `sql_sessions_draw.rs`.

use super::*;

impl SqlSessionsView {    pub(super) fn auto_refresh_menu(&self) -> Menu {
        let item = |id: u32, secs: u32, label: &'static str| {
            let it = MenuItem::new(id, tr(label));
            if self.auto_secs == secs { it.shortcut("✓") } else { it }
        };
        Menu {
            items: vec![
                item(M_AUTO_OFF, 0, "Aggiornamento automatico: Spento"),
                MenuItem::separator(),
                item(M_AUTO_5, 5, "Ogni 5 secondi"),
                item(M_AUTO_15, 15, "Ogni 15 secondi"),
                item(M_AUTO_30, 30, "Ogni 30 secondi"),
                item(M_AUTO_60, 60, "Ogni 60 secondi"),
                item(M_AUTO_120, 120, "Ogni 2 minuti"),
            ],
        }
    }

    pub(super) fn group_menu(&self) -> Menu {
        let item = |id: u32, g: GroupBy| {
            let it = MenuItem::new(id, g.label());
            if self.group_by == g { it.shortcut("✓") } else { it }
        };
        let ids = [M_GRP_PROGRAM, M_GRP_USER, M_GRP_MACHINE, M_GRP_OSUSER, M_GRP_STATUS, M_GRP_NONE];
        let mut items: Vec<MenuItem> = GroupBy::ALL
            .into_iter()
            .zip(ids)
            .map(|(g, id)| item(id, g))
            .collect();
        items.push(MenuItem::separator());
        items.push(MenuItem::new(M_EXPAND_ALL, tr("Espandi tutti i gruppi")));
        items.push(MenuItem::new(M_COLLAPSE_ALL, tr("Comprimi tutti i gruppi")));
        Menu { items }
    }

    pub fn context_menu(&mut self, x: f32, y: f32) -> Option<Menu> {
        if let Some(i) = self.tree_row_at(x, y)
            && let Some(TreeRow::Session { index: idx, .. }) = self.tree_rows.get(i).cloned()
            && let Some(s) = self.sessions_cache.get(idx)
        {
            self.selected_key = Some(s.key.clone());
        }
        let mut items = Vec::new();
        if let Some(s) = self.selected_session() {
            items.push(MenuItem::new(M_CTX_COPY_ID, &fill("{}: {}", &[tr("Copia ID sessione"), &s.key.display_id(self.rac)])));
            items.push(MenuItem::new(M_CTX_COPY_ROW, tr("Copia dettagli riga")));
            if self.current_statement_sql().is_some_and(|q| !q.trim().is_empty()) || !s.sql_preview.trim().is_empty() {
                items.push(MenuItem::new(M_CTX_COPY_SQL, tr("Copia istruzione SQL")));
                items.push(MenuItem::new(M_CTX_INSERT_SQL, tr("Inserisci SQL nell'editor")));
            }
            items.push(MenuItem::separator());
            if kill_sql(self.engine, KillKind::DisconnectOrCancel, &s.key, self.rac).is_ok() {
                items.push(MenuItem::new(M_CTX_DISCONNECT, tr("Interrompi / Disconnetti sessione…")));
            }
            if kill_sql(self.engine, KillKind::KillImmediate, &s.key, self.rac).is_ok() {
                items.push(MenuItem::new(M_CTX_KILL, tr("Termina sessione (Kill)…")));
            }
            items.push(MenuItem::separator());
        }
        items.push(MenuItem::new(M_CTX_COPY_TABLE, tr("Copia vista corrente (TSV)")));
        items.push(MenuItem::new(M_CTX_REFRESH, tr("Aggiorna sessioni")));
        Some(Menu { items })
    }

    pub fn menu_chosen(&mut self, id: u32) -> Action {
        match id {
            M_AUTO_OFF => self.auto_secs = 0,
            M_AUTO_5 => self.auto_secs = 5,
            M_AUTO_15 => self.auto_secs = 15,
            M_AUTO_30 => self.auto_secs = 30,
            M_AUTO_60 => self.auto_secs = 60,
            M_AUTO_120 => self.auto_secs = 120,
            M_GRP_PROGRAM | M_GRP_USER | M_GRP_MACHINE | M_GRP_OSUSER | M_GRP_STATUS | M_GRP_NONE => {
                self.group_by = match id {
                    M_GRP_PROGRAM => GroupBy::Program,
                    M_GRP_USER => GroupBy::Username,
                    M_GRP_MACHINE => GroupBy::Machine,
                    M_GRP_OSUSER => GroupBy::OsUser,
                    M_GRP_STATUS => GroupBy::Status,
                    _ => GroupBy::None,
                };
                self.collapsed_groups.clear();
                self.tree_scroll = 0;
                self.rebuild_tree();
            }
            M_EXPAND_ALL => {
                self.collapsed_groups.clear();
                self.rebuild_tree();
            }
            M_COLLAPSE_ALL => {
                let groups: Vec<String> = self
                    .sessions_cache
                    .iter()
                    .map(|s| self.group_by.key_of(s))
                    .collect();
                self.collapsed_groups.extend(groups);
                self.tree_scroll = 0;
                self.rebuild_tree();
            }
            M_CTX_REFRESH => return Action::Refresh,
            M_CTX_COPY_ID => {
                if let Some(s) = self.selected_session() {
                    clipboard::set_text(&s.key.display_id(self.rac));
                }
            }
            M_CTX_COPY_ROW => {
                if let Some(s) = self.selected_session() {
                    let line = format!(
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        s.key.display_id(self.rac),
                        s.username,
                        s.program,
                        s.machine,
                        s.osuser,
                        s.status.label(),
                        s.wait_event
                    );
                    clipboard::set_text(&line);
                }
            }
            M_CTX_COPY_SQL => {
                if let Some(sql) = self.best_selected_sql() {
                    clipboard::set_text(&sql);
                }
            }
            M_CTX_INSERT_SQL => {
                if let Some(sql) = self.best_selected_sql() {
                    return Action::InsertSql(ensure_trailing_newline(&sql));
                }
            }
            M_CTX_DISCONNECT => {
                if let Some(row) = self.selected_session().cloned() {
                    return Action::ConfirmKill { row: Box::new(row), kind: KillKind::DisconnectOrCancel };
                }
            }
            M_CTX_KILL => {
                if let Some(row) = self.selected_session().cloned() {
                    return Action::ConfirmKill { row: Box::new(row), kind: KillKind::KillImmediate };
                }
            }
            M_CTX_COPY_TABLE => {
                let tsv = self.export_current_tsv();
                if !tsv.is_empty() {
                    clipboard::set_text(&tsv);
                }
            }
            _ => {}
        }
        Action::None
    }

    pub(super) fn current_statement_sql(&self) -> Option<String> {
        let snap = mon::snapshot(&self.conn_name);
        match snap.detail_data {
            Some(DetailPayload::Statement(st)) if !st.sql_text.trim().is_empty() => Some(st.sql_text),
            _ => self.selected_session().map(|s| s.sql_preview.clone()).filter(|s| !s.trim().is_empty()),
        }
    }

    fn best_selected_sql(&self) -> Option<String> {
        if self.detail_tab == DetailTab::OpenCursors
            && let Some(DetailPayload::Grid(g)) = mon::snapshot(&self.conn_name).detail_data
            && let Some(sel) = self.detail_sel
            && let Some(row) = g.rows.get(sel)
            && let Some(sql) = row.last()
            && !sql.trim().is_empty()
        {
            return Some(sql.clone());
        }
        self.current_statement_sql()
    }

    fn export_current_tsv(&self) -> String {
        let snap = mon::snapshot(&self.conn_name);
        if self.detail_tab == DetailTab::CurrentStatement
            && self.stmt_sub_tab == StmtSubTab::ExplainPlan
            && let Some(DetailPayload::Statement(st)) = &snap.detail_data
            && !st.plan.is_empty()
        {
            let mut out = String::from("Step\tMetrics\n");
            for n in &st.plan {
                let indent = "  ".repeat(n.depth);
                out.push_str(&format!("{indent}{}\t{}\n", n.display_step(), n.metrics_summary()));
            }
            return out;
        }
        if self.main_tab == MainTab::Sessions {
            let mut out = String::from("SID\tUsername\tProgram\tMachine\tOSUser\tServer\tStatus\tWait\tBlocking\n");
            for r in &self.tree_rows {
                if let TreeRow::Session { index: i, .. } = r
                    && let Some(s) = self.sessions_cache.get(*i)
                {
                    let blk = s.blocking_sid.map(|b| b.to_string()).unwrap_or_default();
                    out.push_str(&format!(
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                        s.key.display_id(self.rac),
                        s.username,
                        s.program,
                        s.machine,
                        s.osuser,
                        s.server,
                        s.status.label(),
                        s.wait_event,
                        blk
                    ));
                }
            }
            return out;
        }
        if let Some(g) = snap.main_grids.get(&self.main_tab) {
            return grid_to_tsv(g);
        }
        String::new()
    }
}
