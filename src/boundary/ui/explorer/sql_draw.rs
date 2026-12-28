//! Disegno della barra SQL e del pannello «Risultati» (schede, strumenti e filtro, griglia,
//! Messaggi, Traccia, riga di stato) con lo stile condiviso dei pannelli interni
//! (src/boundary/ui/widgets.rs, src/entity/style.rs; studio in docs/studi/STUDIO-ESTETICA.md
//! sezioni 1-4). Geometria, mouse e tastiera restano in `sql_panel.rs`; vista record,
//! modalità testo e visualizzatore di valore in `sql_viewer.rs`.

use super::viewer::TOP_H;
use super::super::editor::Geo as EditorGeo;
use super::{BAR, BarBtn, CONN_ICON, Drag, HEAD_H, MSG_H, MsgBtn, ROW_H, STATUS_H, Scroll, SelKind, SqlPanel, TABS_H, TRACE_TAB, TabMode, Tool, char_w, comma, measure, parse_color};
use crate::boundary::platform::gfx::{Draw, Font, hex};
use crate::boundary::system::sql as runner;
use crate::boundary::ui::icons::Icon;
use crate::boundary::ui::scrollbar::Bar;
use crate::boundary::ui::widgets::{self, FieldLook};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::sql::{ColClass, SqlConfig, cell_display, elapsed_label};
use crate::entity::sql_view as sv;
use crate::entity::style;
use crate::entity::style::glyph;
use crate::entity::text::buffer::{Buffer, vcol};
use crate::entity::theme::Theme;

/// Zona del `ChevronDown` a destra del campo della connessione.
const CHEVRON_ZONE: f32 = 22.0;
/// Rientro ai lati della barretta di focus sotto la scheda attiva.
const TAB_FOCUS_INSET: f32 = 8.0;

/// Riga (0..`n`) sotto l'ordinata `y` in un elenco a righe alte `row_h` che comincia in `top`,
/// scorso di `scroll`; `None` sopra l'elenco o sotto l'ultima riga.
pub(super) fn row_under(top: f32, scroll: f32, row_h: f32, n: usize, y: f32) -> Option<usize> {
    if y < top || row_h <= 0.0 {
        return None;
    }
    let k = ((y - top + scroll) / row_h).floor();
    (k >= 0.0 && (k as usize) < n).then_some(k as usize)
}

/// Barretta d'accento da 2 DIP in fondo alla scheda attiva quando i risultati hanno la tastiera.
fn tab_focus_bar(r: Rect) -> Rect {
    Rect::new(r.x + TAB_FOCUS_INSET, r.y + r.h - style::LIST_ACCENT_W, (r.w - 2.0 * TAB_FOCUS_INSET).max(0.0), style::LIST_ACCENT_W)
}

/// Nome della connessione: il pallino, l'icona del motore e la freccia sono disegnati a parte.
fn conn_name(label: &str) -> &str {
    label
}

/// Zona del `ChevronDown` nel campo della connessione `r`.
fn conn_chevron(r: Rect) -> Rect {
    Rect::new(r.x + r.w - CHEVRON_ZONE, r.y, CHEVRON_ZONE.min(r.w), r.h)
}

/// Aspetto di un pulsante della barra: «Esegui» è l'azione principale, «Rollback» distruttiva.
fn bar_style(b: BarBtn) -> widgets::Style {
    match b {
        BarBtn::Run => widgets::Style::Primary,
        BarBtn::Rollback => widgets::Style::Danger,
        _ => widgets::Style::Normal,
    }
}

/// Glifo del pulsante della barra SQL (la connessione ha il campo a discesa, non un glifo).
fn bar_glyph(b: BarBtn) -> Option<char> {
    match b {
        BarBtn::Connection => None,
        BarBtn::Run | BarBtn::RunAll => Some(glyph::PLAY),
        BarBtn::Cancel => Some(glyph::STOP),
        BarBtn::Commit => Some(glyph::CHECK_MARK),
        BarBtn::Rollback => Some(glyph::UNDO),
    }
}

impl SqlPanel {
    /// Riga sotto il mouse nella griglia o nella vista record (per l'hover); `None` altrove.
    pub(super) fn hover_row(&self, x: f32, y: f32) -> Option<usize> {
        let g = self.geo.grid;
        if !g.contains(x, y) {
            return None;
        }
        let tb = self.current()?;
        match tb.mode {
            TabMode::Grid if x >= g.x + self.geo.num_w => row_under(g.y + HEAD_H, tb.scroll_y, ROW_H, tb.n(), y),
            TabMode::Record if tb.n() > 0 => row_under(g.y + TOP_H, tb.rec_y, ROW_H, tb.rs.columns.len(), y),
            _ => None,
        }
    }

    /// Disegna la barra SQL nel rettangolo `bar`: connessione come elenco a discesa, pulsanti
    /// condivisi («Esegui» primario), stato a destra.
    pub fn draw_bar(&mut self, d: &mut Draw, bar: Rect, t: &Theme, hover: Option<(f32, f32)>, cfg: &SqlConfig) {
        self.geo.bar = bar;
        self.autocommit = cfg.autocommit;
        let o = widgets::tones(t);
        d.fill(bar.x, bar.y, bar.w, bar.h, hex(o.chrome));
        let label = self.conn_label();
        let conn = self.conn.as_deref().and_then(|n| cfg.find(n));
        let dot = conn.and_then(|c| parse_color(&c.color)).unwrap_or(if conn.is_some() { t.ok } else { t.muted });
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        let mut right = bar.x;
        for (b, r, text) in self.bar_buttons(bar, Some(d), &label) {
            let enabled = match b {
                BarBtn::Cancel => self.running(),
                BarBtn::Run | BarBtn::RunAll => !self.running(),
                BarBtn::Commit | BarBtn::Rollback => !self.running() && self.conn.as_deref().is_some_and(runner::is_open),
                BarBtn::Connection => true,
            };
            let hot = hovered(&r) && enabled;
            if b == BarBtn::Connection {
                // Elenco a discesa: pallino nel colore della connessione (o glifo della
                // connessione se non ce n'è una scelta), icona del motore, nome (dato
                // dell'utente: non tradotto) e ChevronDown.
                widgets::field_box(d, t, r, FieldLook { hover: hot, ..FieldLook::default() });
                let ty = style::center_y(r.y, r.h, 17.0);
                if self.conn.is_some() {
                    d.ellipse(r.x + 17.0, r.y + r.h / 2.0, 4.0, 4.0, hex(dot), None);
                } else {
                    widgets::icon(d, glyph::CONNECTION, Rect::new(r.x + 8.0, r.y, 18.0, r.h), glyph::Size::Column, hex(t.muted));
                }
                let mut tx = r.x + 28.0;
                // Icona del motore (stessa larghezza riservata in `bar_buttons`).
                if self.conn.is_some() {
                    if let Some(c) = conn {
                        Icon::Sql(c.engine()).draw(d, t, tx, r.y + (r.h - CONN_ICON) / 2.0, CONN_ICON, 1.0);
                    }
                    tx += CONN_ICON + 4.0;
                }
                let chev = conn_chevron(r);
                d.text(conn_name(&text), tx, ty, (chev.x - tx).max(0.0), r.h, hex(t.fg), Font::Ui);
                widgets::chevron(d, chev, hex(if hot { t.accent } else { t.muted }));
            } else if let Some(code) = bar_glyph(b) {
                widgets::draw_button_icon(d, t, r, code, &text, bar_style(b), enabled, hot, false);
            } else {
                widgets::draw_button(d, t, r, &text, bar_style(b), enabled, hot, false);
            }
            right = r.x + r.w;
        }
        // Stato a destra: in esecuzione, sola lettura, colore (conferma per le modifiche).
        let mut status = String::new();
        if self.running() {
            status = match self.batch {
                Some((i, n)) => fill("in esecuzione (blocco {} di {})…", &[&i.to_string(), &n.to_string()]),
                None => tr("in esecuzione…").into(),
            };
        } else if conn.is_some_and(|c| c.read_only) {
            status = tr("sola lettura").into();
        } else if !cfg.autocommit {
            status = tr("commit manuale").into();
        } else if conn.is_some_and(|c| parse_color(&c.color).is_some()) && cfg.confirm_writes {
            status = tr("modifiche con conferma").into();
        }
        if !status.is_empty() {
            let w = d.r.ui_text_width(&status);
            let x = (bar.x + bar.w - w - 12.0).max(right + 10.0);
            // Se non ci sta tutto accanto ai pulsanti non si disegna (non deve sovrapporsi).
            if x + w <= bar.x + bar.w - 4.0 {
                d.ui_text(&status, x, style::center_y(bar.y, bar.h, 18.0), bar.x + bar.w - x, 18.0, hex(if self.running() { t.warn } else { crate::entity::style::secondary(t) }));
            }
        }
    }

    /// Sottolinea nell'editor il testo indicato dall'ultimo errore (finché il testo non cambia).
    pub fn draw_mark(&mut self, d: &mut Draw, buf: &Buffer, geo: &EditorGeo, scroll: (f32, f32), t: &Theme) {
        let Some(m) = &mut self.mark else { return };
        match m.version {
            None => m.version = Some(buf.version),
            Some(v) if v != buf.version => {
                self.mark = None;
                return;
            }
            _ => {}
        }
        let (area, lh, cw) = (geo.text, geo.line_h, geo.cw);
        if area.w <= 0.0 || lh <= 0.0 {
            return;
        }
        let x_text = area.x + geo.gutter;
        d.push_clip(x_text, area.y, (area.w - geo.gutter).max(0.0), area.h);
        for line in m.from.line..=m.to.line.min(buf.lines.len().saturating_sub(1)) {
            let Some(l) = buf.lines.get(line) else { break };
            let y = area.y + line as f32 * lh - scroll.1;
            if y + lh < area.y || y > area.y + area.h {
                continue;
            }
            let c0 = if line == m.from.line { vcol(l, m.from.col.min(l.len())) } else { 0 };
            let c1 = if line == m.to.line { vcol(l, m.to.col.min(l.len())) } else { vcol(l, l.len()) };
            let x0 = x_text - scroll.0 + c0 as f32 * cw;
            let w = (c1.saturating_sub(c0)).max(1) as f32 * cw;
            d.fill(x0, y, w, lh, hex(t.err).with_alpha(0.16));
            d.fill(x0, y + lh - 2.0, w, 2.0, hex(t.err));
        }
        d.pop_clip();
    }

    /// Disegna il pannello risultati in `r` (vuoto se 0 di altezza). `et` è il tema
    /// dell'editor (palette di sintassi del visualizzatore di valori).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_results(&mut self, d: &mut Draw, r: Rect, t: &Theme, et: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        self.geo.results = r;
        self.tools.clear();
        self.msg_btns.clear();
        self.more_rect = None;
        self.log_rect = None;
        self.bars.clear();
        if self.trace_tab {
            self.refresh_trace();
        }
        if r.h <= 0.0 {
            self.geo.tabs = Rect::new(r.x, r.y, 0.0, 0.0);
            self.geo.grid = self.geo.tabs;
            self.geo.viewer = self.geo.tabs;
            self.geo.status = self.geo.tabs;
            return;
        }
        let o = widgets::tones(t);
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        let divider_hot = matches!(self.drag, Drag::Divider { .. }) || hover.is_some_and(|(x, y)| self.over_divider(x, y));
        d.fill(r.x, r.y, r.w, if divider_hot { 3.0 } else { 1.0 }, hex(if divider_hot { t.accent } else { o.border }));
        // Schede: pillole con raggio 4, `selected` l'attiva (barretta d'accento sotto se i
        // risultati hanno la tastiera), `hoverChrome` sotto il mouse.
        self.geo.tabs = Rect::new(r.x, r.y + 1.0, r.w, TABS_H);
        let tabs = self.geo.tabs;
        d.fill(tabs.x, tabs.y, tabs.w, tabs.h, hex(o.chrome));
        let mut tabs_end = tabs.x;
        for (i, rr, label) in self.tab_rects(Some(d)) {
            let active = if self.trace_tab { i == TRACE_TAB } else { i == self.tab };
            if active {
                d.fill_round(rr.x, rr.y, rr.w, rr.h, style::RADIUS_CONTROL, hex(o.selected));
                if focused && self.grid_focus {
                    let a = tab_focus_bar(rr);
                    d.fill_round(a.x, a.y, a.w, a.h, a.h / 2.0, hex(t.accent));
                }
            } else if hover.is_some_and(|(x, y)| rr.contains(x, y)) {
                d.fill_round(rr.x, rr.y, rr.w, rr.h, style::RADIUS_CONTROL, hex(o.hover_chrome));
            }
            let err = i == self.tabs.len() && self.msgs.iter().any(|m| m.error);
            let color = if err { t.err } else if active { t.fg } else { crate::entity::style::secondary(t) };
            d.text(&label, rr.x + 10.0, style::center_y(rr.y, rr.h, 17.0), rr.w - 12.0, rr.h, hex(color), Font::Ui);
            tabs_end = rr.x + rr.w;
        }
        self.draw_tools(d, tabs, tabs_end, t, hover, focused);
        let body = Rect::new(r.x, tabs.y + tabs.h, r.w, (r.h - TABS_H - 1.0 - STATUS_H).max(0.0));
        let status = Rect::new(r.x, r.y + r.h - STATUS_H, r.w, STATUS_H);
        self.geo.status = status;
        // Visualizzatore di valore a destra.
        let show_viewer = self.viewer_open && self.current().is_some_and(|t| t.mode != TabMode::Text);
        let vw = if show_viewer { (body.w * 0.4).clamp(220.0, 640.0).min(body.w - 160.0).max(0.0) } else { 0.0 };
        self.geo.grid = Rect::new(body.x, body.y, body.w - vw, body.h);
        self.geo.viewer = Rect::new(body.x + body.w - vw, body.y, vw, body.h);
        let g = self.geo.grid;
        if self.trace_tab {
            self.geo.num_w = 0.0;
            self.draw_trace(d, g, t, focused);
        } else if self.tab < self.tabs.len() {
            match self.tabs[self.tab].mode {
                TabMode::Grid => self.draw_grid(d, g, t, hover, focused),
                TabMode::Record => self.draw_record(d, g, t, hover, focused),
                TabMode::Text => self.draw_text_mode(d, g, t),
            }
        } else {
            self.geo.num_w = 0.0;
            self.draw_messages(d, g, t, hover, focused);
        }
        if vw > 0.0 {
            // Il visualizzatore è un campo a parte: si prende la cella senza copiarla.
            let mut viewer = std::mem::take(&mut self.viewer);
            let (key, col, value) = self.viewer_cell();
            let bar = viewer.draw(d, self.geo.viewer, t, et, hover, key, col, value);
            self.viewer = viewer;
            self.bars.extend(bar.map(|b| (Scroll::Viewer, true, b)));
        }
        for (_, _, b) in &self.bars {
            b.draw(d, t, hover);
        }
        self.draw_status(d, status, t, hover);
        d.pop_clip();
    }

    /// Strumenti a destra delle schede: filtro, griglia/testo, menu ⋯.
    fn draw_tools(&mut self, d: &mut Draw, tabs: Rect, tabs_end: f32, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        let y = tabs.y + 3.0;
        let h = tabs.h - 6.0;
        let ty = style::center_y(y, h, 17.0);
        let mut x = tabs.x + tabs.w - 8.0;
        let menu = Rect::new(x - 28.0, y, 28.0, h);
        x = menu.x - 6.0;
        let mcol = hex(t.fg);
        widgets::icon_button(d, t, menu, glyph::MORE, glyph::Size::Column, glyph::Zone::Chrome, hovered(&menu), mcol);
        self.tools.push((menu, Tool::Menu));
        let Some(tab_mode) = self.current().map(|tb| tb.mode) else { return };
        let mode_label = if tab_mode == TabMode::Text { "Griglia" } else { "Testo" };
        let mw = d.r.ui_text_width(mode_label) + 18.0;
        let mode = Rect::new(x - mw, y, mw, h);
        x = mode.x - 8.0;
        widgets::tool_frame(d, t, mode, hovered(&mode), true);
        d.ui_text(mode_label, mode.x + 9.0, ty, mw, h, hex(t.fg));
        self.tools.push((mode, Tool::Mode));
        // Campo del filtro (solo se c'è posto dopo le schede).
        let fw = 200.0f32.min(x - tabs_end - 12.0);
        if fw < 80.0 {
            return;
        }
        let field = Rect::new(x - fw, y, fw, h);
        let active = focused && self.grid_focus && self.filter_focus;
        let (text, scroll, caret, sel, has_sel) = {
            let Some(tb) = self.tabs.get_mut(self.tab) else { return };
            let measure = |s: &str| d.r.ui_text_width(s);
            tb.filter_edit.keep_visible((fw - 7.0 - 26.0).max(10.0), &measure);
            let e = &tb.filter_edit;
            (e.text.clone(), e.scroll, e.caret, e.sel(), e.has_sel())
        };
        let mut carets = vec![(0usize, 0.0f32)];
        for (i, ch) in text.char_indices() {
            let end = i + ch.len_utf8();
            carets.push((end, d.r.ui_text_width(&text[..end])));
        }
        self.filter_carets = carets;
        widgets::field_box(d, t, field, FieldLook { focused: active, hover: hovered(&field), error: false });
        let tx = field.x + 7.0 - scroll;
        let clip_w = if text.is_empty() { fw - 4.0 } else { fw - 26.0 };
        d.push_clip(field.x + 2.0, field.y, clip_w, field.h);
        if text.is_empty() {
            d.ui_text(tr("Filtra le righe caricate."), field.x + 7.0, ty, fw - 12.0, h, hex(crate::entity::style::secondary(t)).with_alpha(0.8));
        } else {
            if active && has_sel {
                let (a, b) = sel;
                let (xa, xb) = (d.r.ui_text_width(&text[..a]), d.r.ui_text_width(&text[..b]));
                d.fill(tx + xa, field.y + 3.0, xb - xa, h - 6.0, hex(t.accent).with_alpha(0.3));
            }
            d.text(&text, tx, ty, 4000.0, h, hex(t.fg), Font::Ui);
            if active {
                let cx = tx + d.r.ui_text_width(&text[..caret]);
                if crate::boundary::ui::blink::show(true) {
                    d.fill(cx - 0.5, field.y + 4.0, 1.5, h - 8.0, hex(t.terminal.cursor));
                }
            }
        }
        d.pop_clip();
        if !text.is_empty() {
            let clear = Rect::new(field.x + fw - 24.0, y + 1.0, 22.0, h - 2.0);
            let hot = hovered(&clear);
            widgets::icon_button(d, t, clear, glyph::CANCEL, glyph::Size::Header, glyph::Zone::Pane, hot, hex(if hot { t.fg } else { t.muted }));
            self.tools.push((clear, Tool::FilterClear));
        }
        self.tools.push((field, Tool::Filter));
    }

    fn draw_messages(&mut self, d: &mut Draw, r: Rect, t: &Theme, hover: Option<(f32, f32)>, _focused: bool) {
        let lines = self.msg_lines().len();
        let max = (lines as f32 * MSG_H + 12.0 - r.h).max(0.0);
        self.msg_scroll = self.msg_scroll.clamp(0.0, max);
        self.bars.extend(Bar::new(true, Rect::new(r.x + r.w - BAR, r.y, BAR, r.h), r.h, max, self.msg_scroll).map(|b| (Scroll::Msgs, true, b)));
        let mut y = r.y + 6.0 - self.msg_scroll;
        let sel = self.msg_sel.map(|(a, b)| (a.min(b), a.max(b)));
        let sel_color = hex(widgets::tones(t).selected);
        let hovered = |r: &Rect| hover.is_some_and(|(x, y)| r.contains(x, y));
        let mut btns = Vec::new();
        d.push_clip(r.x, r.y, r.w, r.h);
        let mut k = 0usize;
        for (mi, m) in self.msgs.iter().enumerate() {
            let text_lines: Vec<&str> = if m.text.is_empty() { vec![""] } else { m.text.lines().collect() };
            for (li, line) in text_lines.iter().enumerate() {
                let visible = y + MSG_H >= r.y && y <= r.y + r.h;
                if visible {
                    if sel.is_some_and(|(a, b)| k >= a && k <= b) {
                        d.fill(r.x, y - 1.0, r.w, MSG_H, sel_color);
                    }
                    let mut right = r.x + r.w - 10.0;
                    // Pulsanti sulla prima riga di un errore: Copia, e la posizione nell'editor.
                    if m.error && li == 0 {
                        let cw = d.r.ui_text_width("Copia") + 14.0 + 17.0;
                        let copy = Rect::new(right - cw, y, cw, MSG_H - 2.0);
                        right = copy.x - 6.0;
                        btns.push((copy, mi, MsgBtn::Copy));
                        if let Some((_, _, label)) = &m.at {
                            let lw = d.r.ui_text_width(label) + 24.0 + 17.0;
                            let go = Rect::new(right - lw, y, lw, MSG_H - 2.0);
                            right = go.x - 6.0;
                            btns.push((go, mi, MsgBtn::Goto));
                        }
                        for &(br, _, b) in btns.iter().rev().take(if m.at.is_some() { 2 } else { 1 }) {
                            widgets::tool_frame(d, t, br, hovered(&br), true);
                            match b {
                                MsgBtn::Copy => {
                                    widgets::icon(d, glyph::COPY, Rect::new(br.x + 5.0, br.y, 14.0, br.h), glyph::Size::Header, hex(t.fg));
                                    d.ui_text("Copia", br.x + 21.0, br.y + 1.0, br.w - 21.0, br.h, hex(t.fg));
                                }
                                MsgBtn::Goto => {
                                    let label = m.at.as_ref().map_or(String::new(), |a| a.2.clone());
                                    widgets::icon(d, glyph::REVEAL, Rect::new(br.x + 5.0, br.y, 14.0, br.h), glyph::Size::Header, hex(t.accent));
                                    d.text(&label, br.x + 21.0, br.y + 1.0, (br.w - 21.0).max(0.0), br.h, hex(t.accent), Font::Ui);
                                }
                            }
                        }
                    }
                    d.text(line, r.x + 12.0, y, (right - r.x - 16.0).max(10.0), MSG_H, hex(if m.error { t.err } else { t.fg }), Font::Ui);
                }
                y += MSG_H;
                k += 1;
            }
        }
        d.pop_clip();
        self.msg_btns = btns;
    }

    /// Scheda «Traccia»: una voce per riga, la più recente in fondo (seguita finché non si scorre
    /// verso l'alto), errori in rosso, righe selezionabili e copiabili come i Messaggi.
    fn draw_trace(&mut self, d: &mut Draw, r: Rect, t: &Theme, _focused: bool) {
        let n = self.trace.len();
        let max = (n as f32 * MSG_H + 12.0 - r.h).max(0.0);
        self.trace_scroll = self.trace_scroll.clamp(0.0, max);
        self.bars.extend(Bar::new(true, Rect::new(r.x + r.w - BAR, r.y, BAR, r.h), r.h, max, self.trace_scroll).map(|b| (Scroll::Trace, true, b)));
        let sel = self.trace_sel.map(|(a, b)| (a.min(b), a.max(b)));
        let sel_color = hex(widgets::tones(t).selected);
        d.push_clip(r.x, r.y, r.w, r.h);
        if n == 0 {
            d.ui_text(tr("Nessuna attività SQL finora."), r.x + 12.0, r.y + 6.0, r.w - 20.0, MSG_H, hex(crate::entity::style::secondary(t)));
        }
        let first = (self.trace_scroll / MSG_H).floor() as usize;
        let rows = (r.h / MSG_H).ceil() as usize + 1;
        for (k, (line, err)) in self.trace.iter().enumerate().skip(first).take(rows) {
            let y = r.y + 6.0 + k as f32 * MSG_H - self.trace_scroll;
            if sel.is_some_and(|(a, b)| k >= a && k <= b) {
                d.fill(r.x, y - 1.0, r.w, MSG_H, sel_color);
            }
            d.text(line, r.x + 12.0, y, (r.w - 24.0).max(10.0), MSG_H, hex(if *err { t.err } else { t.fg }), Font::Ui);
        }
        d.pop_clip();
    }

    /// Collegamento della riga di stato («Carica altre righe», «Apri il file di log»): testo
    /// d'accento, sotto il mouse fondo `hoverChrome` arrotondato.
    fn status_link(d: &mut Draw, t: &Theme, r: Rect, s: Rect, label: &str, hover: Option<(f32, f32)>) {
        if hover.is_some_and(|(x, y)| r.contains(x, y)) {
            d.fill_round(r.x, r.y, r.w, r.h, style::RADIUS_CONTROL, hex(widgets::tones(t).hover_chrome));
        }
        d.ui_text(label, r.x + 8.0, s.y + 3.0, r.w, s.h, hex(t.accent));
    }

    fn draw_status(&mut self, d: &mut Draw, s: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        d.fill(s.x, s.y, s.w, s.h, hex(widgets::tones(t).chrome));
        if self.trace_tab {
            // Traccia: numero di voci, collegamento al file di log, suggerimento di copia.
            let hint = tr("Ctrl+C copia la traccia");
            let mut right = s.x + s.w - 12.0;
            let w = d.r.ui_text_width(hint);
            right -= w;
            d.ui_text(hint, right, s.y + 3.0, w + 4.0, s.h, hex(crate::entity::style::secondary(t)));
            right -= 16.0;
            if runner::trace::log_path().is_some_and(|p| p.is_file()) {
                let label = tr("Apri il file di log");
                let lw = d.r.ui_text_width(label) + 16.0;
                let lr = Rect::new(right - lw, s.y + 2.0, lw, s.h - 4.0);
                right = lr.x - 10.0;
                Self::status_link(d, t, lr, s, label, hover);
                self.log_rect = Some(lr);
            }
            let n = self.trace.len();
            let text = if n == 1 { tr("1 voce (tutte le connessioni)").to_string() } else { fill("{} voci (tutte le connessioni)", &[&n.to_string()]) };
            d.text(&text, s.x + 12.0, s.y + 3.0, (right - s.x - 16.0).max(10.0), s.h, hex(crate::entity::style::secondary(t)), Font::Ui);
            return;
        }
        let running = self.running();
        let mut more_label = None;
        let text = match self.tabs.get_mut(self.tab) {
            Some(tab) => {
                let n = tab.n();
                let loaded = tab.rs.rows.len();
                let mut parts = vec![if tab.view.filter.trim().is_empty() {
                    if loaded == 1 { tr("1 riga").to_string() } else { fill("{} righe", &[&loaded.to_string()]) }
                } else {
                    fill("{} di {} righe caricate (filtro)", &[&n.to_string(), &loaded.to_string()])
                }];
                if let Some((c, asc)) = tab.view.sort {
                    let name = tab.rs.columns.get(c).map_or("", |c| c.name.as_str());
                    parts.push(fill("ordinate per {} {} (solo le righe caricate)", &[name, if asc { "▲" } else { "▼" }]));
                }
                if tab.rs.truncated && tab.more && !running {
                    more_label = Some(tr("Carica altre righe"));
                } else if tab.rs.truncated {
                    parts.push(tr("limite raggiunto: altre righe non lette").into());
                }
                if tab.done {
                    parts.push(elapsed_label(tab.elapsed_ms, comma()));
                } else {
                    parts.push(tr("lettura…").into());
                }
                if let Some(sel) = tab.sel {
                    let key = (sel, loaded, tab.view_gen);
                    if tab.stats.as_ref().is_none_or(|(k, _)| *k != key) {
                        let (rr, cc) = sel.ranges(n, tab.rs.columns.len());
                        let st = sv::stats(&tab.rs, &tab.view.rows(rr), cc);
                        let mut text = if st.cells == 1 { tr("1 cella").to_string() } else { fill("{} celle", &[&st.cells.to_string()]) };
                        if let Some(l) = sv::stats_label(&st, comma()) {
                            text = format!("{text}  ·  {l}");
                        }
                        tab.stats = Some((key, text));
                    }
                    if let Some((_, text)) = &tab.stats {
                        parts.push(text.clone());
                    }
                }
                parts.join("  ·  ")
            }
            None => {
                let errors = self.msgs.iter().filter(|m| m.error).count();
                if errors > 0 { fill("{} errori", &[&errors.to_string()]) } else { String::new() }
            }
        };
        let hint = if self.current().is_some() { "Ctrl+C copia (TSV)" } else if !self.msgs.is_empty() { "Ctrl+C copia i messaggi" } else { "" };
        let mut right = s.x + s.w - 12.0;
        if !hint.is_empty() {
            let w = d.r.ui_text_width(hint);
            right -= w;
            d.ui_text(hint, right, s.y + 3.0, w + 4.0, s.h, hex(crate::entity::style::secondary(t)));
            right -= 16.0;
        }
        if let Some(label) = more_label {
            let w = d.r.ui_text_width(label) + 16.0;
            let r = Rect::new(right - w, s.y + 2.0, w, s.h - 4.0);
            right = r.x - 10.0;
            Self::status_link(d, t, r, s, label, hover);
            self.more_rect = Some(r);
        }
        d.text(&text, s.x + 12.0, s.y + 3.0, (right - s.x - 16.0).max(10.0), s.h, hex(crate::entity::style::secondary(t)), Font::Ui);
    }

    /// Griglia virtualizzata del risultato corrente in `g`: intestazioni e numeri di riga in
    /// tono `raised`, fili `border`, righe alterne come prima, `hoverPane` sulla riga sotto il
    /// mouse, `selected` sulle celle scelte e contorno `accent` sulla cella corrente quando i
    /// risultati hanno la tastiera.
    fn draw_grid(&mut self, d: &mut Draw, g: Rect, t: &Theme, hover: Option<(f32, f32)>, focused: bool) {
        let cw = char_w(d);
        let tab = self.tab;
        let Some(tb) = self.tabs.get_mut(tab) else { return };
        measure(tb, cw);
        let n = tb.n();
        let num_w = (tb.rs.rows.len().max(1).to_string().len().max(2) as f32 * cw + 18.0).round();
        self.geo.num_w = num_w;
        self.clamp_scroll();
        let hot = hover.and_then(|(x, y)| self.hover_row(x, y));
        let keys = focused && self.grid_focus;
        let tb = &self.tabs[tab];
        let o = widgets::tones(t);
        let data_x = g.x + num_w;
        let rows_y = g.y + HEAD_H;
        let view_h = (g.h - HEAD_H).max(0.0);
        let first = (tb.scroll_y / ROW_H).floor() as usize;
        let last = (first + (view_h / ROW_H).ceil() as usize + 1).min(n);
        let (sel_rows, sel_cols) = tb.sel.map_or((0..0, 0..0), |s| s.ranges(n, tb.rs.columns.len()));
        let sel_color = hex(o.selected);
        let line = hex(o.border);
        // Colonne visibili: x di partenza di ognuna.
        let mut xs = Vec::with_capacity(tb.widths.len());
        let mut x = data_x - tb.scroll_x;
        for w in &tb.widths {
            xs.push(x);
            x += w;
        }
        let visible: Vec<usize> = (0..tb.widths.len()).filter(|&k| xs[k] + tb.widths[k] > data_x && xs[k] < g.x + g.w).collect();

        // Righe (sfondo alternato, hover, selezione, celle).
        d.push_clip(data_x, rows_y, (g.w - num_w).max(0.0), view_h);
        for r in first..last {
            let y = rows_y + r as f32 * ROW_H - tb.scroll_y;
            if hot == Some(r) {
                d.fill(data_x, y, g.w, ROW_H, hex(o.hover_pane));
            } else if r % 2 == 1 {
                d.fill(data_x, y, g.w, ROW_H, hex(t.surface).with_alpha(0.25));
            }
            let row = &tb.rs.rows[tb.view.row(r)];
            for &k in &visible {
                let (cx, w) = (xs[k], tb.widths[k]);
                if sel_rows.contains(&r) && sel_cols.contains(&k) {
                    d.fill(cx, y, w, ROW_H, sel_color);
                }
                let class = tb.rs.columns[k].class;
                let max_chars = ((w - 12.0) / cw).floor().max(1.0) as usize;
                match row.get(k).and_then(|v| v.as_deref()) {
                    None => d.text("NULL", cx + 6.0, y + 2.0, w - 10.0, ROW_H, hex(crate::entity::style::secondary(t)).with_alpha(0.8), Font::Ui),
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
            // Filo sotto la riga.
            d.fill(data_x, y + ROW_H - 1.0, g.w, 1.0, line);
        }
        // Fili verticali fra le colonne.
        for &k in &visible {
            d.fill(xs[k] + tb.widths[k] - 1.0, rows_y, 1.0, view_h, line);
        }
        // Cella corrente: contorno d'accento quando i risultati hanno la tastiera.
        if let Some(s) = tb.sel.filter(|s| keys && s.cur.0 < n && (first..last).contains(&s.cur.0) && visible.contains(&s.cur.1)) {
            let (k, y) = (s.cur.1, rows_y + s.cur.0 as f32 * ROW_H - tb.scroll_y);
            d.outline(xs[k] + 0.5, y + 0.5, tb.widths[k] - 2.0, ROW_H - 2.0, hex(t.accent), 1.0);
        }
        d.pop_clip();

        // Intestazione fissa (tono `raised`): nome, tipo e verso dell'ordinamento.
        d.fill(g.x, g.y, g.w, HEAD_H, hex(o.raised));
        d.push_clip(data_x, g.y, (g.w - num_w).max(0.0), HEAD_H);
        for &k in &visible {
            let (cx, w) = (xs[k], tb.widths[k]);
            let c = &tb.rs.columns[k];
            if sel_cols.contains(&k) && tb.sel.is_some_and(|s| s.kind == SelKind::Cols) {
                d.fill(cx, g.y, w, HEAD_H, sel_color);
            }
            let sorted = tb.view.sort.filter(|(sc, _)| *sc == k).map(|(_, asc)| if asc { glyph::UP } else { glyph::DOWN });
            let arrow_w = if sorted.is_some() { 14.0 } else { 0.0 };
            let max_chars = ((w - 12.0 - arrow_w) / cw).floor().max(1.0) as usize;
            d.text(&cell_display(&c.name, max_chars), cx + 6.0, g.y + 2.0, w - 10.0 - arrow_w, 18.0, hex(t.fg), Font::Ui);
            d.text(&cell_display(&c.type_name, max_chars), cx + 6.0, g.y + 18.0, w - 10.0, 16.0, hex(crate::entity::style::secondary(t)), Font::Ui);
            if let Some(a) = sorted {
                widgets::icon(d, a, Rect::new(cx + w - 16.0, g.y + 1.0, 14.0, 16.0), glyph::Size::Header, hex(t.accent));
            }
            d.fill(cx + w - 1.0, g.y + 4.0, 1.0, HEAD_H - 8.0, line);
        }
        d.pop_clip();
        d.fill(g.x, g.y + HEAD_H - 1.0, g.w, 1.0, line);

        // Numeri di riga (della riga nel risultato), fissi a sinistra, nello stesso tono.
        d.fill(g.x, rows_y, num_w, view_h, hex(o.raised));
        d.push_clip(g.x, rows_y, num_w, view_h);
        for r in first..last {
            let y = rows_y + r as f32 * ROW_H - tb.scroll_y;
            if sel_rows.contains(&r) && tb.sel.is_some() {
                d.fill(g.x, y, num_w, ROW_H, sel_color);
            } else if hot == Some(r) {
                d.fill(g.x, y, num_w, ROW_H, hex(o.hover_raised));
            }
            let s = (tb.view.row(r) + 1).to_string();
            let tw = s.len() as f32 * cw;
            d.text(&s, g.x + num_w - 8.0 - tw, y + 2.0, tw + 6.0, ROW_H, hex(crate::entity::style::secondary(t)), Font::Ui);
        }
        d.pop_clip();
        d.fill(g.x + num_w - 1.0, g.y, 1.0, g.h, line);
        if tb.rs.columns.is_empty() {
            d.ui_text("Nessuna colonna", data_x + 12.0, rows_y + 8.0, 300.0, 18.0, hex(crate::entity::style::secondary(t)));
        } else if n == 0 && tb.done {
            let msg = if tb.view.active() && !tb.rs.rows.is_empty() { "Nessuna riga caricata corrisponde al filtro" } else { "Nessuna riga" };
            d.ui_text(msg, data_x + 12.0, rows_y + 8.0, 400.0, 18.0, hex(crate::entity::style::secondary(t)));
        }

        // Barre di scorrimento (stessi limiti di `clamp_scroll`).
        let content_h = n as f32 * ROW_H;
        let view_h = (g.h - HEAD_H - BAR).max(ROW_H);
        let content_w: f32 = tb.widths.iter().sum();
        let view_w = (g.w - num_w - BAR).max(10.0);
        let vbar = Bar::new(true, Rect::new(g.x + g.w - BAR, rows_y, BAR, view_h), view_h, content_h - view_h, tb.scroll_y);
        let hbar = Bar::new(false, Rect::new(data_x, g.y + g.h - BAR, view_w, BAR), view_w, content_w - view_w, tb.scroll_x);
        self.bars.extend(vbar.map(|b| (Scroll::Grid, true, b)));
        self.bars.extend(hbar.map(|b| (Scroll::Grid, false, b)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_under_the_pointer() {
        // Righe da 22 che cominciano a 100, scorse di 30: y = 100 → riga 1 (30 / 22).
        assert_eq!(row_under(100.0, 30.0, 22.0, 10, 100.0), Some(1));
        assert_eq!(row_under(100.0, 0.0, 22.0, 10, 121.9), Some(0));
        assert_eq!(row_under(100.0, 0.0, 22.0, 10, 122.0), Some(1));
        // Sopra l'elenco (intestazione) e sotto l'ultima riga: nessuna.
        assert_eq!(row_under(100.0, 0.0, 22.0, 10, 99.0), None);
        assert_eq!(row_under(100.0, 0.0, 22.0, 3, 100.0 + 3.0 * 22.0), None);
        assert_eq!(row_under(100.0, 0.0, 22.0, 0, 105.0), None);
        assert_eq!(row_under(100.0, 0.0, 0.0, 5, 105.0), None);
    }

    #[test]
    fn tab_focus_bar_sits_at_the_bottom() {
        let a = tab_focus_bar(Rect::new(10.0, 3.0, 80.0, 22.0));
        assert_eq!(a, Rect::new(18.0, 23.0, 64.0, 2.0));
        assert_eq!(tab_focus_bar(Rect::new(0.0, 0.0, 10.0, 22.0)).w, 0.0);
    }

    #[test]
    fn connection_field_parts() {
        assert_eq!(conn_name("prod"), "prod");
        let c = conn_chevron(Rect::new(8.0, 4.0, 150.0, 22.0));
        assert_eq!(c, Rect::new(136.0, 4.0, CHEVRON_ZONE, 22.0));
        assert_eq!(c.x + c.w, 158.0);
    }

    #[test]
    fn run_is_the_primary_action() {
        assert_eq!(bar_style(BarBtn::Run), widgets::Style::Primary);
        assert_eq!(bar_style(BarBtn::Rollback), widgets::Style::Danger);
        for b in [BarBtn::RunAll, BarBtn::Cancel, BarBtn::Commit, BarBtn::Connection] {
            assert_eq!(bar_style(b), widgets::Style::Normal);
        }
    }

    /// Ogni comando della barra SQL (tranne la connessione, che è un elenco a discesa) ha un
    /// glifo della stessa famiglia; i comandi opposti usano glifi diversi.
    #[test]
    fn bar_commands_use_the_shared_icon_font() {
        assert_eq!(bar_glyph(BarBtn::Connection), None);
        for b in [BarBtn::Run, BarBtn::RunAll, BarBtn::Cancel, BarBtn::Commit, BarBtn::Rollback] {
            let code = bar_glyph(b).expect("glifo del comando");
            assert!(glyph::is_icon(code), "{b:?}: {:X}", code as u32);
        }
        assert_eq!(bar_glyph(BarBtn::Run), Some(glyph::PLAY));
        assert_eq!(bar_glyph(BarBtn::Cancel), Some(glyph::STOP));
        assert_eq!(bar_glyph(BarBtn::Commit), Some(glyph::CHECK_MARK));
        assert_eq!(bar_glyph(BarBtn::Rollback), Some(glyph::UNDO));
        assert_eq!(bar_glyph(BarBtn::RunAll), Some(glyph::PLAY));
    }

    #[test]
    fn hover_row_follows_grid_and_record() {
        use crate::entity::sql::{Column, ResultSet};
        let mut p = SqlPanel::new(std::path::Path::new("C:\\nessuno\\q.sql"));
        let rs = ResultSet { columns: vec![Column { name: "id".into(), type_name: "int".into(), class: ColClass::Int }], rows: (0..5).map(|i| vec![Some(i.to_string().into())].into_boxed_slice()).collect(), truncated: false };
        p.tabs.push(super::super::Tab::new(0, rs));
        p.tab = 0;
        p.geo.grid = Rect::new(0.0, 0.0, 300.0, 300.0);
        p.geo.num_w = 30.0;
        // Intestazione, numeri di riga e sotto l'ultima riga: niente hover.
        assert_eq!(p.hover_row(100.0, 10.0), None);
        assert_eq!(p.hover_row(10.0, HEAD_H + 1.0), None);
        assert_eq!(p.hover_row(100.0, HEAD_H + 5.0 * ROW_H + 1.0), None);
        assert_eq!(p.hover_row(100.0, HEAD_H + 2.0 * ROW_H + 1.0), Some(2));
        // Fuori dalla griglia.
        assert_eq!(p.hover_row(400.0, HEAD_H + 1.0), None);
        // Vista record: una riga per colonna sotto l'intestazione.
        p.tabs[0].mode = TabMode::Record;
        assert_eq!(p.hover_row(100.0, TOP_H + 1.0), Some(0));
        assert_eq!(p.hover_row(100.0, TOP_H + ROW_H + 1.0), None);
        // Modalità testo: nessuna riga.
        p.tabs[0].mode = TabMode::Text;
        assert_eq!(p.hover_row(100.0, TOP_H + 1.0), None);
    }
}
