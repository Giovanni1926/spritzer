//! Disegno della vista «Analisi delle sessioni» con lo stile condiviso dei pannelli interni
//! (src/boundary/ui/widgets.rs, src/entity/style.rs; studio in docs/studi/STUDIO-ESTETICA.md
//! sezioni 2-4): intestazione con etichetta di sezione e pulsanti condivisi, barra dei filtri con
//! campo e interruttori condivisi («Termina» distruttivo), schede a pillola, tabelle con
//! intestazioni `raised`, fili `border`, selezione `selected` e hover `hoverPane` come la griglia
//! dei risultati. Geometria, mouse e tastiera restano in `sql_sessions_view.rs`.

use super::super::sql_schema::{monitor_connect_string, monitor_quiet};
use super::{COL_H, DragKind, EditField, SUB_BAR_H, SqlSessionsView, SqlViewCache, TAB_H, row_h};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::sql::sessions as mon;
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::widgets::{self, FieldLook};
use crate::boundary::ui::{es, structure};
use crate::entity::i18n::tr;
use crate::entity::layout::Rect;
use crate::entity::sql::{SqlConfig, SqlConnection};
use crate::entity::sql_sessions::{
    DetailPayload, DetailTab, GridData, GroupBy, KillKind, LongOpRow, MainTab, PlanNode, SessionStatus, StatementBundle,
    StmtSubTab, TreeRow, supports_sessions, visible_plan_nodes,
};
use crate::entity::sql_view as sv;
use crate::entity::style;
use crate::entity::text::buffer::char_cols;
use crate::entity::text::syntax::{self, Lang};
use crate::entity::theme::Theme;
use std::borrow::Cow;

/// Zona del `ChevronDown` dentro il pulsante «Raggruppa».
const CHEVRON_ZONE: f32 = 16.0;

fn hit(hover: Option<(f32, f32)>, r: Rect) -> bool {
    hover.is_some_and(|(x, y)| r.contains(x, y))
}

impl SqlSessionsView {
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, et: &Theme, conn: Option<&SqlConnection>, cfg: &SqlConfig, hover: Option<(f32, f32)>) {
        self.rect = r;
        self.sync_connection(conn, cfg);
        let snap = mon::snapshot(&self.conn_name);
        if snap.sessions != self.sessions_cache {
            self.sessions_cache = snap.sessions.clone();
            self.rebuild_tree();
        } else if self.tree_rows.is_empty() && !self.sessions_cache.is_empty() {
            self.rebuild_tree();
        }
        // Se c'è una sessione selezionata e i suoi dettagli per la scheda corrente non sono ancora
        // stati chiesti, li chiediamo silenziosamente se la connessione è già pronta!
        if let Some(c) = conn
            && self.fetch_details
            && supports_sessions(c.engine())
            && let Some(sel) = self.selected_session().cloned()
        {
            let name = c.name.trim();
            let stamp = (name.to_string(), sel.key.clone(), self.detail_tab, self.rac);
            if self.last_detail_loaded.as_ref() != Some(&stamp) && monitor_quiet(c) {
                self.last_detail_loaded = Some(stamp);
                if let Ok(cs) = monitor_connect_string(c, None) {
                    let _ = mon::fetch_detail(name, c.engine(), cs, self.detail_tab, sel.key, self.rac);
                }
            }
        }

        let o = widgets::tones(t);
        let hover = hover.filter(|&(x, y)| (r.contains(x, y) || self.over_edge(x, y)) && self.drag.is_none());
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(o.chrome));
        let edge_hot = matches!(self.drag, Some(DragKind::LeftEdge(..))) || hover.is_some_and(|(x, y)| self.over_edge(x, y));
        d.fill(r.x, r.y, if edge_hot { 3.0 } else { 1.0 }, r.h, hex(if edge_hot { t.accent } else { o.border }));

        self.draw_header(d, t, conn, &snap, hover);
        self.draw_toolbar(d, t, hover);
        if let Some(br) = self.banner_rect()
            && let Some((msg, is_err)) = &self.banner
        {
            let col = if *is_err { hex(t.err) } else { hex(t.accent) };
            d.fill(br.x + 1.0, br.y, br.w - 1.0, br.h, col.with_alpha(0.14));
            widgets::rule(d, t, br.x + 1.0, br.y + br.h - 1.0, br.w - 1.0, 1.0);
            d.ui_text(msg, br.x + style::PANEL_PAD_COLUMN, style::center_y(br.y, br.h, 18.0), (br.w - 2.0 * style::PANEL_PAD_COLUMN).max(0.0), br.h, col);
        }

        if conn.is_none() {
            let b = self.body_rect();
            d.ui_text(tr("Scegli una connessione nella barra SQL."), b.x + 12.0, b.y + 10.0, b.w - 24.0, 22.0, hex(crate::entity::style::secondary(t)));
            d.pop_clip();
            return;
        }
        if let Some(c) = conn
            && !supports_sessions(c.engine())
        {
            let b = self.body_rect();
            d.ui_text(
                tr("L'analisi delle sessioni è disponibile per Oracle, SQL Server, PostgreSQL e MySQL."),
                b.x + 12.0,
                b.y + 10.0,
                b.w - 24.0,
                22.0,
                hex(t.muted),
            );
            d.pop_clip();
            return;
        }

        let sp = self.split_rects();
        self.draw_master_pane(d, sp.master, t, &snap, hover);
        if let Some(det) = sp.detail {
            // Divisore: fondo del pannello con un filo `border` al centro, `accent` se preso.
            let s = sp.splitter;
            let split_hot = matches!(self.drag, Some(DragKind::Splitter)) || hit(hover, s);
            if split_hot {
                d.fill(s.x, s.y, s.w, s.h, hex(t.accent));
            } else if sp.horizontal {
                widgets::rule(d, t, s.x + (s.w / 2.0).floor(), s.y, 1.0, s.h);
            } else {
                widgets::rule(d, t, s.x, s.y + (s.h / 2.0).floor(), s.w, 1.0);
            }
            self.draw_detail_pane(d, det, t, et, &snap, hover);
        }
        d.pop_clip();
    }

    fn draw_header(&self, d: &mut Draw, t: &Theme, conn: Option<&SqlConnection>, snap: &mon::MonitorSnapshot, hover: Option<(f32, f32)>) {
        let h = self.header_rect();
        widgets::rule(d, t, h.x + 1.0, h.y + h.h - 1.0, h.w - 1.0, 1.0);
        // Etichetta di sezione (Semibold 11, senza maiuscolo forzato) come le risorse del
        // database (#108): icona del motore, nome della connessione com'è e contatore.
        let mut tx = h.x + style::PANEL_PAD_COLUMN;
        if let Some(c) = conn {
            let side = es(16.0);
            Icon::Sql(c.engine()).draw(d, t, tx, h.y + (h.h - side) / 2.0, side, 1.0);
            tx += side + es(6.0);
        }
        let active_n = self.sessions_cache.iter().filter(|s| s.status == SessionStatus::Active).count();
        let total_n = self.sessions_cache.len();
        let title = match conn {
            Some(c) if total_n > 0 => format!("{} · {}  ({}/{})", tr("SESSIONI"), c.name.trim(), active_n, total_n),
            Some(c) => format!("{} · {}", tr("SESSIONI"), c.name.trim()),
            None => tr("SESSIONI").to_string(),
        };
        let auto_b = self.auto_btn();
        structure::section_label(d, t, &title, tx, h.y, (auto_b.x - tx - 6.0).max(0.0), h.h, crate::boundary::ui::explorer_scale());

        // Aggiornamento automatico: interruttore della barra (acceso con un intervallo scelto).
        use crate::entity::style::glyph as g;
        let auto_on = self.auto_secs > 0;
        let auto_lbl = if auto_on { format!("{}s", self.auto_secs) } else { String::new() };
        let auto_code = if auto_on { g::SYNC } else { g::TIMER };
        toggle_button(d, t, auto_b, &auto_lbl, auto_on, true, false, Some(auto_code), hover);

        let busy = snap.loading_main || snap.loading_detail;
        let flip_glyph = if self.is_horizontal() { g::DOCK_BOTTOM } else { g::DOCK_RIGHT };
        for (b, code, lit) in [(self.flip_btn(), flip_glyph, false), (self.refresh_btn(), g::SYNC, busy)] {
            let hot = hit(hover, b);
            let col = if lit { t.accent } else if hot { t.fg } else { t.muted };
            widgets::icon_button(d, t, b, code, g::Size::Column, g::Zone::Chrome, hot, hex(col));
        }
        widgets::close_button(d, t, self.close_btn(), hit(hover, self.close_btn()));
    }

    fn draw_toolbar(&self, d: &mut Draw, t: &Theme, hover: Option<(f32, f32)>) {
        let bar = self.tools_rect();
        widgets::rule(d, t, bar.x + 1.0, bar.y + bar.h - 1.0, bar.w - 1.0, 1.0);

        let fb = self.filter_box_rect();
        let editing = self.editing == Some(EditField::MainFilter);
        filter_field(d, t, fb, &self.filter_text, tr("Filtra…"), editing, hit(hover, fb), self.filter_clear_rect(), hover);

        if let Some(ab) = self.active_only_btn() {
            toggle_button(d, t, ab, tr("Attive"), self.active_only, true, false, None, hover);
        }
        if let Some(gb) = self.group_btn() {
            toggle_button(d, t, gb, self.group_by.label(), self.group_by != GroupBy::None, true, true, None, hover);
        }
        toggle_button(d, t, self.details_btn(), tr("Dettagli"), self.fetch_details, true, false, None, hover);
        if let Some(rb) = self.rac_btn() {
            toggle_button(d, t, rb, "RAC", self.rac, true, false, None, hover);
        }

        let has_sel = self.selected_session().is_some();
        if let Some(db) = self.disconnect_btn() {
            let lbl = KillKind::DisconnectOrCancel.button_label(self.engine);
            widgets::draw_button(d, t, db, lbl, widgets::Style::Normal, has_sel, has_sel && hit(hover, db), false);
        }
        let kb = self.kill_btn();
        widgets::draw_button(d, t, kb, KillKind::KillImmediate.button_label(self.engine), widgets::Style::Danger, has_sel, has_sel && hit(hover, kb), false);
    }

    fn draw_master_pane(&mut self, d: &mut Draw, m: Rect, t: &Theme, snap: &mon::MonitorSnapshot, hover: Option<(f32, f32)>) {
        d.push_clip(m.x, m.y, m.w, m.h);
        // Barra delle 4 schede principali: pillole come le schede dei risultati.
        widgets::rule(d, t, m.x, m.y + TAB_H - 1.0, m.w, 1.0);
        for (tab, r) in self.main_tab_rects() {
            tab_pill(d, t, r, tab.label(), self.main_tab == tab, hit(hover, r));
        }

        let below = Rect::new(m.x, m.y + TAB_H, m.w, (m.h - TAB_H).max(0.0));
        if let Some(err) = snap.main_error.as_deref() {
            self.draw_message(d, below, t, err, true);
            d.pop_clip();
            return;
        }
        if snap.version == 0 && !snap.loading_main {
            self.draw_message(d, below, t, tr("Premi ⟳ per leggere le sessioni attive sul database."), false);
            d.pop_clip();
            return;
        }
        if snap.loading_main && self.sessions_cache.is_empty() && !snap.main_grids.contains_key(&self.main_tab) {
            self.draw_message(d, below, t, tr("Lettura delle sessioni in corso…"), false);
            d.pop_clip();
            return;
        }

        if self.main_tab == MainTab::Sessions {
            self.draw_sessions_tree(d, m, t, hover);
        } else if let Some(grid) = snap.main_grids.get(&self.main_tab) {
            draw_grid(d, below, t, grid, &self.filter_text, &mut self.main_grid_scroll, self.main_grid_sel, hover);
        }
        d.pop_clip();
    }

    fn draw_sessions_tree(&mut self, d: &mut Draw, m: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        let o = widgets::tones(t);
        // Intestazione colonne dell'elenco sessioni (adattiva alla larghezza), tono `raised`.
        let ch = Rect::new(m.x, m.y + TAB_H, m.w, COL_H);
        let cols = session_columns(ch);
        let heads: Vec<(&str, f32, f32)> = cols.iter().map(|&(lbl, x, w)| (tr(lbl), x, w)).collect();
        grid_head(d, t, ch, &heads);

        let l = self.main_list_rect();
        d.fill(l.x, l.y, l.w, l.h, hex(t.bg));
        if self.tree_rows.is_empty() {
            d.ui_text(tr("Nessuna sessione corrispondente ai filtri."), l.x + 12.0, l.y + 8.0, l.w - 24.0, 22.0, hex(crate::entity::style::secondary(t)));
            return;
        }
        let vis = (l.h / row_h()).floor().max(1.0) as usize;
        self.tree_scroll = self.tree_scroll.min(self.tree_rows.len().saturating_sub(vis));
        let hovered = hover.and_then(|(x, y)| self.tree_row_at(x, y));
        let line = hex(o.border);

        d.push_clip(l.x, l.y, l.w, l.h);
        for (row_i, tr_row) in self.tree_rows.iter().enumerate().skip(self.tree_scroll).take(vis + 1) {
            let y = l.y + (row_i - self.tree_scroll) as f32 * row_h();
            let rh = row_h();
            match tr_row {
                TreeRow::Group { name, count, active, blocked, expanded } => {
                    d.fill(l.x, y, l.w, rh, hex(if hovered == Some(row_i) { o.hover_chrome } else { o.chrome }));
                    widgets::tree_arrow(d, Rect::new(l.x + 6.0, y, es(14.0), rh), *expanded, es(style::ICON_XS), hex(t.muted));
                    let busy_n = active + blocked;
                    let badge = if busy_n > 0 {
                        format!("{name}  ({count} · {busy_n} {})", tr("attive"))
                    } else {
                        format!("{name}  ({count})")
                    };
                    let col = if *blocked > 0 {
                        hex(t.err)
                    } else if busy_n > 0 {
                        hex(t.fg)
                    } else {
                        hex(t.muted)
                    };
                    d.etext(&badge, l.x + 22.0, y + es(2.0), (l.w - 28.0).max(0.0), rh, col);
                }
                TreeRow::Session { index: idx, .. } => {
                    let Some(s) = self.sessions_cache.get(*idx) else { continue };
                    let sel = self.selected_key.as_ref().is_some_and(|k| k.same_session(&s.key));
                    let blocked = s.blocking_sid.is_some();
                    let active = s.status == SessionStatus::Active;

                    // Selezione e hover come la griglia dei risultati; le sessioni bloccate
                    // restano velate di rosso.
                    if sel {
                        d.fill(l.x, y, l.w, rh, hex(o.selected));
                    } else if hovered == Some(row_i) {
                        d.fill(l.x, y, l.w, rh, hex(o.hover_pane));
                    } else if blocked {
                        d.fill(l.x, y, l.w, rh, hex(t.err).with_alpha(0.14));
                    }

                    let indent = if self.group_by == GroupBy::None { 8.0 } else { 20.0 };
                    let dot_col = if blocked {
                        hex(t.err)
                    } else if active {
                        hex(t.ok)
                    } else {
                        hex(t.muted).with_alpha(0.45)
                    };
                    d.fill_round(l.x + indent, y + (rh - 7.0) / 2.0, 7.0, 7.0, 3.5, dot_col);

                    let fg = if blocked {
                        hex(t.err)
                    } else if active || sel {
                        hex(t.fg)
                    } else {
                        hex(t.fg).with_alpha(0.8)
                    };

                    let primary = s.primary_label(self.group_by);
                    if let Some((_, cx, cw)) = cols.first() {
                        let px = cx + indent + 11.0;
                        d.etext(primary, px, y + es(2.0), (cx + cw - px - 4.0).max(0.0), rh, fg);
                    }
                    for &(lbl, cx, cw) in cols.iter().skip(1) {
                        let val: Cow<'_, str> = match lbl {
                            "Utente" => (&s.username).into(),
                            "Macchina" => (&s.machine).into(),
                            "Utente OS" => (&s.osuser).into(),
                            "Server" => (&s.server).into(),
                            "Stato" => {
                                if let Some(bsid) = s.blocking_sid {
                                    format!("BLOCKED ({bsid})").into()
                                } else {
                                    s.status.label().into()
                                }
                            }
                            "SID" => s.key.display_id(self.rac).into(),
                            _ => "".into(),
                        };
                        let c = if lbl == "Stato" && active && !blocked { hex(t.ok) } else { fg };
                        d.etext(&val, cx + style::GRID_CELL_PAD, y + es(2.0), (cw - style::GRID_CELL_PAD - 2.0).max(0.0), rh, c);
                    }
                }
            }
            d.fill(l.x, y + rh - 1.0, l.w, 1.0, line);
        }
        draw_vscroll(d, l, self.tree_rows.len(), vis, self.tree_scroll, t);
        d.pop_clip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_detail_pane(&mut self, d: &mut Draw, det: Rect, t: &Theme, et: &Theme, snap: &mon::MonitorSnapshot, hover: Option<(f32, f32)>) {
        let o = widgets::tones(t);
        d.push_clip(det.x, det.y, det.w, det.h);
        widgets::rule(d, t, det.x, det.y + TAB_H - 1.0, det.w, 1.0);

        let (dtabs, lnav, rnav) = self.detail_tab_strip();
        for (nav, glyph) in [(lnav, "‹"), (rnav, "›")] {
            if let Some(b) = nav {
                let hot = hit(hover, b);
                if hot {
                    let p = style::tab_pill(b);
                    d.fill_round(p.x, p.y, p.w, p.h, style::RADIUS_CONTROL, hex(o.hover_chrome));
                }
                let gw = d.r.ui_text_width(glyph);
                d.ui_text(glyph, b.x + (b.w - gw) / 2.0, style::center_y(b.y, b.h, 18.0), b.w, b.h, hex(if hot { t.fg } else { crate::entity::style::secondary(t) }));
            }
        }
        for (tab, r) in dtabs {
            tab_pill(d, t, r, tab.label(), self.detail_tab == tab, hit(hover, r));
        }

        let c = Rect::new(det.x, det.y + TAB_H, det.w, (det.h - TAB_H).max(0.0));
        d.fill(c.x, c.y, c.w, c.h, hex(t.bg));

        if self.selected_session().is_none() {
            self.draw_message(d, c, t, tr("Seleziona una sessione nell'elenco per esaminarne i dettagli."), false);
            d.pop_clip();
            return;
        }
        if let Some(err) = snap.detail_error.as_deref() {
            self.draw_message(d, c, t, err, true);
            d.pop_clip();
            return;
        }
        let Some(payload) = snap.detail_data.as_ref() else {
            let txt = if snap.loading_detail {
                tr("Lettura dei dettagli della sessione…")
            } else {
                tr("Nessun dettaglio disponibile.")
            };
            self.draw_message(d, c, t, txt, false);
            d.pop_clip();
            return;
        };

        match payload {
            DetailPayload::KeyValues(kvs) => {
                draw_key_values(d, c, t, kvs, &mut self.detail_scroll, self.detail_sel, hover);
            }
            DetailPayload::Statement(st) => {
                self.draw_statement_bundle(d, c, t, et, st, hover);
            }
            DetailPayload::LongOps(ops) => {
                draw_long_ops(d, c, t, ops, &mut self.detail_scroll);
            }
            DetailPayload::Grid(grid) => {
                if self.detail_tab == DetailTab::Statistics {
                    // Barra filtro rapido dedicata alle statistiche di sessione.
                    d.fill(c.x, c.y, c.w, SUB_BAR_H, hex(o.chrome));
                    widgets::rule(d, t, c.x, c.y + SUB_BAR_H - 1.0, c.w, 1.0);
                    if let Some(sf) = self.stat_filter_rect() {
                        let act = self.editing == Some(EditField::StatFilter);
                        filter_field(d, t, sf, &self.stat_filter, tr("Filtra statistiche…"), act, hit(hover, sf), None, hover);
                    }
                    let area = Rect::new(c.x, c.y + SUB_BAR_H, c.w, (c.h - SUB_BAR_H).max(0.0));
                    draw_grid(d, area, t, grid, &self.stat_filter, &mut self.detail_scroll, self.detail_sel, hover);
                } else {
                    draw_grid(d, c, t, grid, "", &mut self.detail_scroll, self.detail_sel, hover);
                }
            }
        }
        d.pop_clip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_statement_bundle(&mut self, d: &mut Draw, c: Rect, t: &Theme, et: &Theme, st: &StatementBundle, hover: Option<(f32, f32)>) {
        let o = widgets::tones(t);
        // Barra superiore azioni: SQL ID + Copia SQL + Inserisci nell'editor (+ Inserisci EXPLAIN).
        d.fill(c.x, c.y, c.w, SUB_BAR_H, hex(o.chrome));
        widgets::rule(d, t, c.x, c.y + SUB_BAR_H - 1.0, c.w, 1.0);
        let has_sql = !st.sql_text.trim().is_empty();
        if let Some((copy_r, ins_r, exp_r)) = self.stmt_action_rects() {
            let left_max = exp_r.unwrap_or(copy_r).x - c.x - 12.0;
            if left_max > 40.0 {
                let sql_id = self.selected_session().map(|s| s.key.sql_id.as_str()).unwrap_or("");
                let info = if !sql_id.is_empty() {
                    format!("SQL ID: {sql_id}")
                } else if has_sql {
                    tr("Istruzione attiva").to_string()
                } else {
                    tr("Nessuna istruzione in esecuzione").to_string()
                };
                d.ui_text(&info, c.x + style::PANEL_PAD_COLUMN, style::center_y(c.y, SUB_BAR_H, 18.0), left_max, SUB_BAR_H, hex(crate::entity::style::secondary(t)));
            }
            let btn = |d: &mut Draw, r: Rect, label: &str| {
                widgets::draw_button(d, t, r, label, widgets::Style::Normal, has_sql, has_sql && hit(hover, r), false);
            };
            if let Some(er) = exp_r {
                btn(d, er, tr("Inserisci EXPLAIN"));
            }
            btn(d, copy_r, tr("Copia SQL"));
            btn(d, ins_r, tr("Inserisci nell'editor"));
        }

        let body = Rect::new(c.x, c.y + SUB_BAR_H, c.w, (c.h - 2.0 * SUB_BAR_H).max(0.0));
        match self.stmt_sub_tab {
            StmtSubTab::Statement => {
                self.sql_cache.sync(&st.sql_text);
                draw_highlighted_sql(d, body, t, et, &mut self.sql_cache, !has_sql);
            }
            StmtSubTab::ExplainPlan => {
                self.draw_explain_plan(d, body, t, &st.plan, st.plan_note.as_deref().unwrap_or(""), hover);
            }
            StmtSubTab::Information => {
                draw_key_values(d, body, t, &st.info, &mut self.detail_scroll, self.detail_sel, hover);
            }
        }

        // Sotto-schede in fondo (come in Toad: Statement | Explain Plan | Information): pillole
        // con la barretta d'accento in fondo all'attiva.
        let sy = (c.y + c.h - SUB_BAR_H).max(c.y + SUB_BAR_H);
        d.fill(c.x, sy, c.w, SUB_BAR_H, hex(o.chrome));
        widgets::rule(d, t, c.x, sy, c.w, 1.0);
        for (sub, r) in self.stmt_sub_tab_rects() {
            let active = self.stmt_sub_tab == sub;
            tab_pill(d, t, r, sub.label(), active, hit(hover, r));
            if active {
                let a = style::sub_tab_bar(style::tab_pill(r));
                d.fill_round(a.x, a.y, a.w, a.h, a.h / 2.0, hex(t.accent));
            }
        }
    }

    fn draw_explain_plan(&mut self, d: &mut Draw, area: Rect, t: &Theme, nodes: &[PlanNode], note: &str, hover: Option<(f32, f32)>) {
        if nodes.is_empty() {
            let msg = if note.is_empty() {
                tr("Nessun piano di esecuzione presente nella cache del cursore.")
            } else {
                note
            };
            self.draw_message(d, area, t, msg, false);
            return;
        }
        let o = widgets::tones(t);
        // Intestazione albero piano in stile Toad (`Operazione` a sinistra, `Cost · Rows · Bytes` a destra).
        let ch = Rect::new(area.x, area.y, area.w, COL_H);
        let metrics_w = (area.w * 0.34).clamp(110.0, 220.0);
        let split = (ch.w - metrics_w).max(20.0);
        grid_head(
            d,
            t,
            ch,
            &[
                (tr("Piano di esecuzione in cache (Operazione / Oggetto)"), ch.x, split),
                (tr("Cost · Rows · Bytes"), ch.x + split, metrics_w),
            ],
        );

        let vis_nodes = visible_plan_nodes(nodes, &self.collapsed_plan);
        let list = Rect::new(area.x, area.y + COL_H, area.w, (area.h - COL_H).max(0.0));
        let vis = (list.h / row_h()).floor().max(1.0) as usize;
        self.plan_scroll = self.plan_scroll.min(vis_nodes.len().saturating_sub(vis));

        d.push_clip(list.x, list.y, list.w, list.h);
        for (vi, &ni) in vis_nodes.iter().enumerate().skip(self.plan_scroll).take(vis + 1) {
            let n = &nodes[ni];
            let has_children = n.has_children;
            let expanded = !self.collapsed_plan.contains(&n.id);
            let y = list.y + (vi - self.plan_scroll) as f32 * row_h();
            let rh = row_h();
            let hot = hover.is_some_and(|(hx, hy)| hy >= y && hy < y + rh && list.contains(hx, hy));
            row_back(d, t, list.x, y, list.w, rh, self.plan_sel == Some(vi), hot, false);
            let x = list.x + 6.0 + n.depth.min(14) as f32 * es(14.0);
            if has_children {
                widgets::tree_arrow(d, Rect::new(x, y, es(12.0), rh), expanded, es(style::ICON_XS), hex(t.muted));
            }
            let op_x = x + es(14.0);
            let op_max = (list.x + list.w - metrics_w - op_x - 6.0).max(20.0);
            let mut label = n.operation.clone();
            if !n.options.is_empty() {
                label.push(' ');
                label.push_str(&n.options);
            }
            let op_w = d.r.etext_width(&label);
            d.etext(&label, op_x, y + es(2.0), op_max, rh, hex(t.fg));
            if !n.object.is_empty() && op_w + 8.0 < op_max {
                d.etext(&format!("  {}", n.object), op_x + op_w, y + es(2.0), (op_max - op_w).max(0.0), rh, hex(t.accent));
            }
            let mtxt = n.metrics_summary();
            d.etext(&mtxt, list.x + list.w - metrics_w + style::GRID_CELL_PAD, y + es(2.0), metrics_w - 8.0, rh, hex(crate::entity::style::secondary(t)));
            d.fill(list.x, y + rh - 1.0, list.w, 1.0, hex(o.border));
        }
        draw_vscroll(d, list, vis_nodes.len(), vis, self.plan_scroll, t);
        d.pop_clip();
    }

    fn draw_message(&self, d: &mut Draw, area: Rect, t: &Theme, text: &str, is_err: bool) {
        let mut y = area.y + es(8.0);
        let col = hex(if is_err { t.err } else { crate::entity::style::secondary(t) });
        let pad = style::PANEL_PAD_COLUMN;
        for line in wrap_ui(d, text, (area.w - 2.0 * pad).max(40.0)).into_iter().take(14) {
            d.ui_text(&line, area.x + pad, y, (area.w - 20.0).max(0.0), es(20.0), col);
            y += es(19.0);
        }
    }
}

// ---------- helper di disegno ----------

/// Colonne dell'elenco sessioni (etichetta, x, larghezza) nell'intestazione `ch`, adattive alla
/// larghezza.
fn session_columns(ch: Rect) -> Vec<(&'static str, f32, f32)> {
    let w = ch.w;
    let widths: Vec<(&'static str, f32)> = if w >= 660.0 {
        let pr_w = (w - 76.0 - 88.0 - 88.0 - 112.0 - 96.0).max(90.0);
        vec![("Programma", pr_w), ("Utente", 96.0), ("Macchina", 112.0), ("Utente OS", 88.0), ("Stato", 88.0), ("SID", 76.0)]
    } else if w >= 460.0 {
        let pr_w = (w - 72.0 - 84.0 - 104.0).max(90.0);
        vec![("Programma", pr_w), ("Macchina", 104.0), ("Stato", 84.0), ("SID", 72.0)]
    } else {
        let pr_w = (w - 68.0 - 78.0).max(70.0);
        vec![("Programma", pr_w), ("Stato", 78.0), ("SID", 68.0)]
    };
    let mut x = ch.x;
    widths
        .into_iter()
        .map(|(lbl, cw)| {
            let c = (lbl, x, cw);
            x += cw;
            c
        })
        .collect()
}

/// Scheda a pillola nella fascia `r` (schede principali, di dettaglio e sottoschede): raggio 4,
/// `selected` l'attiva, `hoverChrome` sotto il mouse, testo `fg` sull'attiva e `muted` sulle
/// altre, come le schede dei risultati.
fn tab_pill(d: &mut Draw, t: &Theme, r: Rect, label: &str, active: bool, hot: bool) {
    let o = widgets::tones(t);
    let p = style::tab_pill(r);
    if active || hot {
        d.fill_round(p.x, p.y, p.w, p.h, style::RADIUS_CONTROL, hex(if active { o.selected } else { o.hover_chrome }));
    }
    let lw = d.r.ui_text_width(label);
    let fg = if active || hot { t.fg } else { crate::entity::style::secondary(t) };
    d.ui_text(label, r.x + ((r.w - lw) / 2.0).max(4.0), style::center_y(r.y, r.h, 18.0), r.w - 6.0, 20.0, hex(fg));
}

/// Pulsante a interruttore della barra dei filtri (`Attive`, `Raggruppa`, `Dettagli`, `RAC`,
/// aggiornamento automatico) con il disegno condiviso di [`widgets::toggle_frame`]; con
/// `chevron` un `ChevronDown` a destra (il pulsante apre un menu).
#[allow(clippy::too_many_arguments)]
fn toggle_button(d: &mut Draw, t: &Theme, b: Rect, label: &str, active: bool, enabled: bool, chevron: bool, icon: Option<char>, hover: Option<(f32, f32)>) {
    let o = widgets::tones(t);
    let hot = enabled && hit(hover, b);
    widgets::toggle_frame(d, t, b, active, hot, enabled);
    let fg = if !enabled {
        o.disabled
    } else if active {
        t.accent
    } else if hot {
        t.fg
    } else {
        t.muted
    };
    let cz = if chevron { CHEVRON_ZONE } else { 0.0 };
    let lw = d.r.ui_text_width(label);
    let lead = if icon.is_some() { widgets::BUTTON_ICON + if lw > 0.0 { widgets::BUTTON_ICON_GAP } else { 0.0 } } else { 0.0 };
    let total = lead + lw;
    let x = b.x + ((b.w - cz - total) / 2.0).max(4.0);
    if let Some(code) = icon {
        widgets::icon(d, code, Rect::new(x, b.y, widgets::BUTTON_ICON, b.h), crate::entity::style::glyph::Size::Column, hex(fg));
    }
    if lw > 0.0 {
        d.ui_text(label, x + lead, style::center_y(b.y, b.h, 18.0), (b.w - cz - 4.0).max(0.0), 20.0, hex(fg));
    }
    if chevron {
        widgets::chevron(d, Rect::new(b.x + b.w - cz - 4.0, b.y, cz, b.h), hex(fg));
    }
}

/// Campo filtro in linea col controllo condiviso: placeholder `muted`, cursore lampeggiante,
/// «✕» per svuotarlo in `clear` (fondo `hoverPane` sotto il mouse).
#[allow(clippy::too_many_arguments)]
fn filter_field(d: &mut Draw, t: &Theme, f: Rect, text: &str, placeholder: &str, active: bool, hot: bool, clear: Option<Rect>, hover: Option<(f32, f32)>) {
    widgets::field_box(d, t, f, FieldLook { focused: active, hover: hot, error: false });
    let ty = style::center_y(f.y, f.h, 18.0);
    let right = if clear.is_some() { 22.0 } else { 10.0 };
    d.push_clip(f.x + 2.0, f.y, (f.w - 4.0).max(0.0), f.h);
    if text.is_empty() && !active {
        d.ui_text(placeholder, f.x + 7.0, ty, (f.w - 12.0).max(0.0), f.h, hex(crate::entity::style::secondary(t)).with_alpha(0.8));
    } else {
        let tw = d.r.ui_text_width(text);
        d.ui_text(text, f.x + 7.0, ty, (f.w - 7.0 - right).max(0.0), f.h, hex(t.fg));
        if active && crate::boundary::ui::blink::show(true) {
            d.fill((f.x + 7.0 + tw).min(f.x + f.w - 6.0), f.y + 4.0, 1.5, (f.h - 8.0).max(0.0), hex(t.terminal.cursor));
        }
    }
    d.pop_clip();
    if let Some(cb) = clear {
        let hot = hit(hover, cb);
        let inner = Rect::new(cb.x + 2.0, cb.y + 2.0, cb.w - 4.0, cb.h - 4.0);
        let c = hex(if hot { t.fg } else { t.muted });
        widgets::icon_button(d, t, inner, crate::entity::style::glyph::CANCEL, crate::entity::style::glyph::Size::Header, crate::entity::style::glyph::Zone::Pane, hot, c);
    }
}

/// Intestazione di una tabella in `ch`: tono `raised`, nomi `fg`, separatori verticali `border`
/// rientrati di 4 e filo `border` sotto, come la griglia dei risultati.
fn grid_head(d: &mut Draw, t: &Theme, ch: Rect, cols: &[(&str, f32, f32)]) {
    let o = widgets::tones(t);
    d.fill(ch.x, ch.y, ch.w, ch.h, hex(o.raised));
    d.push_clip(ch.x, ch.y, ch.w, ch.h);
    let pad = style::GRID_CELL_PAD;
    for (i, &(name, x, w)) in cols.iter().enumerate() {
        d.ui_text(name, x + pad, style::center_y(ch.y, ch.h, 18.0), (w - pad - 2.0).max(0.0), ch.h, hex(t.fg));
        if i + 1 < cols.len() {
            let s = style::head_separator(x + w, ch.y, ch.h);
            d.fill(s.x, s.y, s.w, s.h, hex(o.border));
        }
    }
    d.pop_clip();
    widgets::rule(d, t, ch.x, ch.y + ch.h - 1.0, ch.w, 1.0);
}

/// Fondo di una riga di tabella: `selected` se scelta, `hoverPane` sotto il mouse, righe alterne
/// velate (`alt`) come la griglia dei risultati.
#[allow(clippy::too_many_arguments)]
fn row_back(d: &mut Draw, t: &Theme, x: f32, y: f32, w: f32, h: f32, sel: bool, hot: bool, alt: bool) {
    let o = widgets::tones(t);
    if sel {
        d.fill(x, y, w, h, hex(o.selected));
    } else if hot {
        d.fill(x, y, w, h, hex(o.hover_pane));
    } else if alt {
        d.fill(x, y, w, h, hex(t.surface).with_alpha(0.25));
    }
}

fn draw_key_values(d: &mut Draw, area: Rect, t: &Theme, kvs: &[(String, String)], scroll: &mut usize, sel: Option<usize>, hover: Option<(f32, f32)>) {
    let o = widgets::tones(t);
    let ch = Rect::new(area.x, area.y, area.w, COL_H);
    let key_w = (area.w * 0.36).clamp(110.0, 210.0);
    let pad = style::PANEL_PAD_COLUMN;
    // Titoli «Parametro» / «Valore» col rientro delle colonne dei pannelli (12).
    grid_head(d, t, ch, &[(tr("Parametro"), ch.x + pad - style::GRID_CELL_PAD, key_w - pad + style::GRID_CELL_PAD), (tr("Valore"), ch.x + key_w, (ch.w - key_w).max(0.0))]);

    let list = Rect::new(area.x, area.y + COL_H, area.w, (area.h - COL_H).max(0.0));
    if kvs.is_empty() {
        d.ui_text(tr("Nessun dato."), list.x + pad, list.y + 8.0, list.w - 24.0, 22.0, hex(crate::entity::style::secondary(t)));
        return;
    }
    let vis = (list.h / row_h()).floor().max(1.0) as usize;
    *scroll = (*scroll).min(kvs.len().saturating_sub(vis));
    d.push_clip(list.x, list.y, list.w, list.h);
    for (i, (k, v)) in kvs.iter().enumerate().skip(*scroll).take(vis + 1) {
        let y = list.y + (i - *scroll) as f32 * row_h();
        let rh = row_h();
        let hot = hover.is_some_and(|(hx, hy)| hy >= y && hy < y + rh && list.contains(hx, hy));
        row_back(d, t, list.x, y, list.w, rh, sel == Some(i), hot, i % 2 == 1);
        let kt = crate::entity::i18n::tr_str(k);
        d.etext(kt, list.x + pad, y + es(2.0), key_w - pad - 4.0, rh, hex(crate::entity::style::secondary(t)));
        d.etext(v, list.x + key_w + style::GRID_CELL_PAD, y + es(2.0), (list.w - key_w - 14.0).max(0.0), rh, hex(t.fg));
        d.fill(list.x, y + rh - 1.0, list.w, 1.0, hex(o.border));
    }
    d.fill(list.x + key_w - 1.0, list.y, 1.0, list.h, hex(o.border));
    draw_vscroll(d, list, kvs.len(), vis, *scroll, t);
    d.pop_clip();
}

#[allow(clippy::too_many_arguments)]
fn draw_grid(d: &mut Draw, area: Rect, t: &Theme, grid: &GridData, filter: &str, scroll: &mut usize, sel: Option<usize>, hover: Option<(f32, f32)>) {
    if grid.columns.is_empty() {
        d.ui_text(tr("Nessuna riga."), area.x + 12.0, area.y + 8.0, area.w - 24.0, 22.0, hex(crate::entity::style::secondary(t)));
        return;
    }
    let o = widgets::tones(t);
    let needle = filter.trim().to_ascii_lowercase();
    let indices: Vec<usize> = (0..grid.rows.len())
        .filter(|&i| needle.is_empty() || grid.rows[i].iter().any(|cell| cell.to_ascii_lowercase().contains(&needle)))
        .collect();

    let ncols = grid.columns.len().max(1);
    let col_w = (area.w / ncols as f32).max(74.0);
    let ch = Rect::new(area.x, area.y, area.w, COL_H);
    let heads: Vec<(&str, f32, f32)> = grid.columns.iter().enumerate().map(|(ci, n)| (n.as_str(), ch.x + ci as f32 * col_w, col_w)).collect();
    grid_head(d, t, ch, &heads);

    let list = Rect::new(area.x, area.y + COL_H, area.w, (area.h - COL_H).max(0.0));
    if indices.is_empty() {
        d.ui_text(tr("Nessuna riga."), list.x + 12.0, list.y + 8.0, list.w - 24.0, 22.0, hex(crate::entity::style::secondary(t)));
        return;
    }
    let vis = (list.h / row_h()).floor().max(1.0) as usize;
    *scroll = (*scroll).min(indices.len().saturating_sub(vis));
    let line = hex(o.border);
    d.push_clip(list.x, list.y, list.w, list.h);
    for (vi, &ri) in indices.iter().enumerate().skip(*scroll).take(vis + 1) {
        let row = &grid.rows[ri];
        let y = list.y + (vi - *scroll) as f32 * row_h();
        let rh = row_h();
        let hot = hover.is_some_and(|(hx, hy)| hy >= y && hy < y + rh && list.contains(hx, hy));
        row_back(d, t, list.x, y, list.w, rh, sel == Some(vi), hot, vi % 2 == 1);
        for (ci, val) in row.iter().enumerate() {
            let cx = list.x + ci as f32 * col_w;
            if cx >= list.x + list.w {
                break;
            }
            d.etext(val, cx + style::GRID_CELL_PAD, y + es(2.0), (col_w - 8.0).min(list.x + list.w - cx - 4.0).max(0.0), rh, hex(t.fg));
        }
        d.fill(list.x, y + rh - 1.0, list.w, 1.0, line);
    }
    // Fili verticali fra le colonne.
    for ci in 1..ncols {
        let x = list.x + ci as f32 * col_w;
        if x >= list.x + list.w {
            break;
        }
        d.fill(x - 1.0, list.y, 1.0, list.h, line);
    }
    draw_vscroll(d, list, indices.len(), vis, *scroll, t);
    d.pop_clip();
}

fn draw_long_ops(d: &mut Draw, area: Rect, t: &Theme, ops: &[LongOpRow], scroll: &mut usize) {
    let pad = style::PANEL_PAD_COLUMN;
    if ops.is_empty() {
        d.ui_text(tr("Nessuna operazione lunga registrata per questa sessione."), area.x + pad, area.y + 10.0, area.w - 24.0, 22.0, hex(crate::entity::style::secondary(t)));
        return;
    }
    let o = widgets::tones(t);
    let card_h = es(48.0);
    let vis = (area.h / card_h).floor().max(1.0) as usize;
    *scroll = (*scroll).min(ops.len().saturating_sub(vis));
    d.push_clip(area.x, area.y, area.w, area.h);
    for (i, op) in ops.iter().enumerate().skip(*scroll).take(vis + 1) {
        let y = area.y + (i - *scroll) as f32 * card_h;
        if i % 2 == 1 {
            d.fill(area.x, y, area.w, card_h, hex(t.surface).with_alpha(0.25));
        }
        d.fill(area.x, y + card_h - 1.0, area.w, 1.0, hex(o.border));
        let title = if op.target.is_empty() { op.opname.clone() } else { format!("{} · {}", op.opname, op.target) };
        let pct_txt = format!("{:.1}%  ({}s / -{}s)", op.pct, op.elapsed_secs, op.remaining_secs);
        let pw = d.r.etext_width(&pct_txt);
        d.etext(&title, area.x + pad, y + es(4.0), (area.w - pw - 2.0 * pad - 4.0).max(20.0), es(20.0), hex(t.fg));
        d.etext(&pct_txt, (area.x + area.w - pw - pad).max(area.x + pad), y + es(4.0), pw + 6.0, es(20.0), hex(t.accent));

        // Barra di avanzamento vettoriale.
        let bx = area.x + pad;
        let by = y + es(24.0);
        let bw = (area.w - 2.0 * pad).max(20.0);
        d.fill_round(bx, by, bw, 6.0, 3.0, hex(o.selected));
        let fill_w = (bw * (op.pct / 100.0).clamp(0.0, 1.0)).max(0.0);
        if fill_w > 0.5 {
            let col = if op.pct >= 99.9 { hex(t.ok) } else { hex(t.accent) };
            d.fill_round(bx, by, fill_w, 6.0, 3.0, col);
        }
        if !op.message.is_empty() {
            d.etext(&op.message, bx, by + 7.0, bw, es(16.0), hex(crate::entity::style::secondary(t)));
        }
    }
    draw_vscroll(d, area, ops.len(), vis, *scroll, t);
    d.pop_clip();
}

fn draw_highlighted_sql(d: &mut Draw, r: Rect, t: &Theme, et: &Theme, cache: &mut SqlViewCache, muted: bool) {
    let pt = d.r.font_size();
    let (adv, ch) = d.r.mono_metrics_pt(pt);
    let adv = adv.max(1.0);
    let lh = (ch * 1.2).ceil();
    let pad = style::PANEL_PAD_COLUMN;
    let body = Rect::new(r.x + pad, r.y + 4.0, (r.w - 2.0 * pad).max(10.0), (r.h - 8.0).max(0.0));
    let cols = ((body.w - 8.0) / adv).floor().max(10.0) as usize;
    if cache.wrapped.0 != cols {
        let rows: Vec<(usize, std::ops::Range<usize>)> = cache
            .lines
            .iter()
            .enumerate()
            .flat_map(|(i, l)| sv::wrap_line(l, cols).into_iter().map(move |rg| (i, rg)))
            .collect();
        cache.wrapped = (cols, rows);
    }
    let total = cache.wrapped.1.len();
    cache.scroll = cache.scroll.clamp(0.0, (total as f32 * lh - body.h + lh).max(0.0));
    let first = (cache.scroll / lh).floor() as usize;
    let last = (first + (body.h / lh).ceil() as usize + 1).min(total);

    d.push_clip(body.x, body.y, body.w, body.h);
    for vi in first..last {
        let (li, range) = cache.wrapped.1[vi].clone();
        let line = &cache.lines[li];
        let y = body.y + vi as f32 * lh - cache.scroll;
        if muted {
            d.text_pt(&line[range], body.x, y, body.w, lh, hex(crate::entity::style::secondary(t)), pt, false, true);
            continue;
        }
        let (spans, _) = syntax::highlight(Lang::Sql, line, cache.states[li]);
        for (s, e, tok) in syntax::runs(line, &spans) {
            let (s, e) = (s.max(range.start), e.min(range.end));
            if s >= e {
                continue;
            }
            let x = body.x + line[range.start..s].chars().map(char_cols).sum::<usize>() as f32 * adv;
            let (bold, italic) = syntax::style(tok);
            d.text_pt(&line[s..e], x, y, body.w, lh, hex(syntax::palette_color(&et.syntax, t.fg, tok)), pt, bold, italic);
        }
    }
    d.pop_clip();
    if total as f32 * lh > body.h && body.h > 0.0 {
        let content = total as f32 * lh;
        let h = (body.h * body.h / content).max(20.0);
        let y = body.y + (body.h - h) * (cache.scroll / (content - body.h + lh).max(1.0)).min(1.0);
        d.fill(r.x + r.w - 5.0, y, 3.0, h, hex(t.muted).with_alpha(0.35));
    }
}

fn draw_vscroll(d: &mut Draw, area: Rect, total: usize, vis: usize, scroll: usize, t: &Theme) {
    if total > vis && area.h > 0.0 {
        let h = (area.h * vis as f32 / total as f32).max(16.0);
        let y = area.y + (area.h - h) * scroll as f32 / (total - vis) as f32;
        d.fill(area.x + area.w - 5.0, y, 3.0, h, hex(t.muted).with_alpha(0.35));
    }
}

fn wrap_ui(d: &Draw, text: &str, max_w: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.lines() {
        let mut line = String::new();
        for word in para.split(' ') {
            let cand = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && d.r.ui_text_width(&cand) > max_w {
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

    #[test]
    fn session_columns_fill_the_header() {
        for w in [300.0, 459.0, 460.0, 659.0, 660.0, 900.0] {
            let ch = Rect::new(10.0, 0.0, w, COL_H);
            let cols = session_columns(ch);
            assert_eq!(cols[0].0, "Programma");
            assert_eq!(cols.last().unwrap().0, "SID");
            // Colonne contigue a partire dal bordo sinistro.
            let mut x = ch.x;
            for &(_, cx, cw) in &cols {
                assert_eq!(cx, x);
                x += cw;
            }
        }
        assert_eq!(session_columns(Rect::new(0.0, 0.0, 700.0, COL_H)).len(), 6);
        assert_eq!(session_columns(Rect::new(0.0, 0.0, 500.0, COL_H)).len(), 4);
        assert_eq!(session_columns(Rect::new(0.0, 0.0, 400.0, COL_H)).len(), 3);
        // Programma prende lo spazio che resta (900 - 460 fissi).
        assert_eq!(session_columns(Rect::new(0.0, 0.0, 900.0, COL_H))[0].2, 440.0);
    }
}
