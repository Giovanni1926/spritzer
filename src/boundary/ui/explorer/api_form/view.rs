//! Disegno del Modulo REST/SOAP con lo stile condiviso dei pannelli interni
//! (src/boundary/ui/widgets.rs, src/entity/style.rs; studio in docs/studi/STUDIO-ESTETICA.md
//! sezioni 2-4): selettori di richiesta e ambiente, metodo e URL, «Invia», schede a pillola,
//! tabelle chiave/valore, Auth, Body, SOAP, divisore e pannello della risposta. Modello, mouse e
//! tastiera restano in `api_form.rs`; qui si disegna e si registrano i rettangoli dei click.

use super::{ApiForm, DEL_W, DIV_H, Drag, Focus, Hit, LINE_H, NOTE_H, Net, PAD, ROW_H, RespTab, SUM_H, TABS_H, TOP_H, Tab, Target, body_lang};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::ui::widgets::{self, FieldLook, Style};
use crate::entity::http_file::{self as hf, Auth, BodyKind, Request};
use crate::entity::i18n::{fill, tr};
use crate::entity::layout::Rect;
use crate::entity::soap::{self, Version};
use crate::entity::style;
use crate::entity::style::glyph;
use crate::entity::text::buffer::{Buffer, col_at, vcol};
use crate::entity::text::syntax::Lang;
use crate::entity::theme::Theme;
use std::collections::BTreeMap;

type Hover = Option<(f32, f32)>;

/// Il mouse è sopra `r`.
fn over(hover: Hover, r: Rect) -> bool {
    hover.is_some_and(|(x, y)| r.contains(x, y))
}

/// Colore del metodo HTTP (invariato).
fn method_color(t: &Theme, m: &str) -> u32 {
    match m {
        "GET" => t.ok,
        "POST" => t.warn,
        "PUT" => t.terminal.ansi[4],
        "PATCH" => t.terminal.ansi[5],
        "DELETE" => t.err,
        _ => t.terminal.ansi[6],
    }
}

/// Colore del codice di stato HTTP (invariato): 2xx `ok`, 3xx `warn`, il resto `err`.
fn status_color(t: &Theme, status: u32) -> u32 {
    match status {
        200..=299 => t.ok,
        300..=399 => t.warn,
        _ => t.err,
    }
}

pub(super) fn size_text(n: usize) -> String {
    let sep = |s: String| if crate::entity::i18n::lang() == crate::entity::i18n::Lang::It { s.replace('.', ",") } else { s };
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        sep(format!("{:.1} KB", n as f64 / 1024.0))
    } else {
        sep(format!("{:.1} MB", n as f64 / 1048576.0))
    }
}

/// Larghezza di un pulsante con l'etichetta.
fn bw(d: &Draw, label: &str) -> f32 {
    d.r.ui_text_width(label) + 20.0
}

/// Larghezza di un elenco a discesa con l'etichetta (testo, rientro e zona del ChevronDown).
fn dropdown_w(d: &Draw, label: &str) -> f32 {
    d.r.ui_text_width(label) + 10.0 + style::DROP_W
}

impl ApiForm {
    fn hit(&mut self, h: Hit, r: Rect) {
        self.hits.push((h, r));
    }

    /// Pulsante condiviso con un glifo a sinistra dell'etichetta (`entity::style::glyph`).
    #[allow(clippy::too_many_arguments)]
    fn button_icon(&mut self, d: &mut Draw, t: &Theme, h: Hit, r: Rect, code: char, label: &str, look: Style, hover: Hover) {
        widgets::draw_button_icon(d, t, r, code, label, look, true, over(hover, r), false);
        self.hit(h, r);
    }

    /// Larghezza di un pulsante con glifo ed etichetta.
    fn icon_btn_w(d: &Draw, label: &str, semibold: bool) -> f32 {
        widgets::button_icon_w(d, label, semibold)
    }

    /// Scelta fra alternative (Auth, tipo di corpo, versione SOAP): pulsante a interruttore,
    /// acceso fondo `accentSoft` e bordo `accent`.
    #[allow(clippy::too_many_arguments)]
    fn choice(&mut self, d: &mut Draw, t: &Theme, h: Hit, r: Rect, label: &str, on: bool, hover: Hover) {
        let hot = over(hover, r);
        widgets::toggle_frame(d, t, r, on, hot, true);
        let lw = d.r.ui_text_width(label);
        d.ui_text(label, r.x + ((r.w - lw) / 2.0).max(4.0), style::center_y(r.y, r.h, 18.0), r.w - 4.0, 20.0, hex(if on || hot { t.fg } else { crate::entity::style::secondary(t) }));
        self.hit(h, r);
    }

    /// Elenco a discesa: riquadro del campo, testo nel colore `fg` e `ChevronDown` a destra.
    #[allow(clippy::too_many_arguments)]
    fn dropdown(&mut self, d: &mut Draw, t: &Theme, h: Hit, r: Rect, label: &str, fg: u32, hover: Hover) {
        let hot = over(hover, r);
        widgets::field_box(d, t, r, FieldLook { hover: hot, ..FieldLook::default() });
        let chev = style::drop_zone(r);
        d.ui_text(label, r.x + 8.0, style::center_y(r.y, r.h, 18.0), (chev.x - r.x - 8.0).max(0.0), r.h, hex(fg));
        widgets::chevron(d, chev, hex(if hot { t.accent } else { t.muted }));
        self.hit(h, r);
    }

    /// Schede a pillola centrate nella fascia alta [`TABS_H`] che comincia in `y`; il click vale
    /// su tutta l'altezza della fascia.
    #[allow(clippy::too_many_arguments)]
    fn pills(&mut self, d: &mut Draw, t: &Theme, x: f32, y: f32, labels: &[(Hit, String, bool)], hover: Hover) {
        let widths: Vec<f32> = labels.iter().map(|(_, l, _)| d.r.ui_text_width(l)).collect();
        let rects = style::pill_row(x, style::center_y(y, TABS_H, style::FORM_PILL_H), style::FORM_PILL_H, &widths);
        for ((h, label, on), rr) in labels.iter().zip(rects) {
            let zone = Rect::new(rr.x, y, rr.w, TABS_H);
            widgets::pill_tab(d, t, rr, label, *on, over(hover, zone));
            self.hit(*h, zone);
        }
    }

    /// Testo monospazio con le `{{variabili}}` colorate (definite: accento, mancanti: errore).
    #[allow(clippy::too_many_arguments)]
    fn mono_vars(&self, d: &mut Draw, text: &str, x0: f32, y: f32, w: f32, fg: u32, t: &Theme, vars: &BTreeMap<String, String>) {
        let mut last = 0;
        let draw = |d: &mut Draw, s: usize, e: usize, c: u32| {
            if s < e {
                let x = x0 + vcol(text, s) as f32 * self.cw;
                d.text_pt(&text[s..e], x, y, w + self.cw * (e - s) as f32, self.ch, hex(c), self.pt, false, false);
            }
        };
        for (s, e, name) in hf::var_spans(text) {
            draw(d, last, s, fg);
            let defined = vars.contains_key(&name) || hf::resolve(&format!("{{{{{name}}}}}"), &BTreeMap::new()).is_ok();
            draw(d, s, e, if defined { t.accent } else { t.err });
            last = e;
        }
        draw(d, last, text.len(), fg);
    }

    /// Campo a una riga: testo (o il campo in modifica con caret e selezione). `framed` = sempre
    /// col riquadro del campo condiviso; le celle delle tabelle lo mostrano solo in modifica.
    #[allow(clippy::too_many_arguments)]
    fn draw_field(&mut self, d: &mut Draw, t: &Theme, h: Hit, r: Rect, value: &str, placeholder: &str, vars: &BTreeMap<String, String>, framed: bool, hover: Hover) {
        let target = self.field_target(h);
        let active = self.field.as_ref().is_some_and(|f| Some(f.target) == target);
        if framed || active {
            let look = FieldLook { focused: active && self.focus == Focus::Field, hover: over(hover, r), error: false };
            widgets::field_box(d, t, r, look);
        }
        self.hit(h, r);
        d.push_clip(r.x + 2.0, r.y, (r.w - 4.0).max(0.0), r.h);
        let ty = r.y + (r.h - self.ch) / 2.0;
        if active {
            self.field_rect = r;
            let cw = self.cw;
            let view = (r.w - 16.0).max(cw);
            let f = self.field.as_mut().unwrap();
            let cx = vcol(&f.text, f.caret) as f32 * cw;
            if cx - f.scroll > view {
                f.scroll = cx - view;
            } else if cx < f.scroll {
                f.scroll = cx;
            }
            let (text, scroll, (a, b), caret) = (f.text.clone(), f.scroll, f.sel(), f.caret);
            let x0 = r.x + 8.0 - scroll;
            if a < b {
                let (c0, c1) = (vcol(&text, a), vcol(&text, b));
                d.fill(x0 + c0 as f32 * cw, r.y + 3.0, (c1 - c0) as f32 * cw, r.h - 6.0, hex(t.accent).with_alpha(0.3));
            }
            self.mono_vars(d, &text, x0, ty, r.w, t.fg, t, vars);
            let focused = self.focus == Focus::Field;
            if crate::boundary::ui::blink::show(focused) {
                d.fill(x0 + vcol(&text, caret) as f32 * cw - 0.5, r.y + 4.0, 1.5, r.h - 8.0, hex(if focused { t.terminal.cursor } else { t.muted }));
            }
        } else if value.is_empty() {
            d.ui_text(placeholder, r.x + 8.0, style::center_y(r.y, r.h, 18.0), r.w - 12.0, r.h, hex(widgets::tones(t).disabled));
        } else {
            self.mono_vars(d, value, r.x + 8.0, ty, r.w - 12.0, t.fg, t, vars);
        }
        d.pop_clip();
    }

    /// Disegna il Modulo nel corpo dell'editor (sotto l'intestazione, sopra la barra di stato).
    /// `et` è il tema dell'editor (palette di sintassi di corpo e risposta).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, et: &Theme, focused: bool, hover: Hover, zoom: f32, buf: &mut Buffer) {
        self.sync(buf);
        self.hits.clear();
        self.area = r;
        self.pt = d.r.font_size() * zoom.min(1.6);
        let (adv, ch) = d.r.mono_metrics_pt(self.pt);
        self.cw = adv.max(1.0);
        self.ch = ch;
        let vars = self.vars();
        let o = widgets::tones(t);
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(o.pane));
        let mut y = r.y;

        // Selettori di richiesta (anche per aggiungerne) e ambiente: elenchi a discesa su una
        // fascia `chrome` col filo `border` sotto.
        {
            d.fill(r.x, y, r.w, TOP_H, hex(o.chrome));
            widgets::rule(d, t, r.x, y + TOP_H - 1.0, r.w, 1.0);
            let (ly, lh) = (y + 4.0, TOP_H - 8.0);
            let ty = style::center_y(y, TOP_H, 18.0);
            let mut x = r.x + PAD;
            d.ui_text("Richiesta:", x, ty, 90.0, 18.0, hex(crate::entity::style::secondary(t)));
            x += d.r.ui_text_width("Richiesta:") + 6.0;
            let label = self.req().map(|q| q.label()).filter(|l| !l.is_empty()).unwrap_or_else(|| tr("Nuova richiesta").to_string());
            let w = dropdown_w(d, &label).min(r.w * 0.45);
            self.dropdown(d, t, Hit::ReqPicker, Rect::new(x, ly, w, lh), &label, t.fg, hover);
            x += w + 16.0;
            d.ui_text("Ambiente:", x, ty, 90.0, 18.0, hex(crate::entity::style::secondary(t)));
            x += d.r.ui_text_width("Ambiente:") + 6.0;
            let label = self.env.clone().unwrap_or_else(|| tr("nessuno").to_string());
            let w = dropdown_w(d, &label).min((r.x + r.w - x - PAD).max(40.0));
            self.dropdown(d, t, Hit::EnvPicker, Rect::new(x, ly, w, lh), &label, t.fg, hover);
            y += TOP_H;
        }
        // Avvisi di lettura.
        let note = if let Some(e) = &self.env_err {
            Some(e.clone())
        } else if buf.lines.iter().any(|l| !l.trim().is_empty()) && self.req().is_none_or(|q| q.url.is_empty()) {
            Some(tr("Manca la riga «METODO URL» della richiesta: scrivi l'URL qui sotto o correggi il Sorgente.").to_string())
        } else {
            None
        };
        if let Some(n) = note {
            d.fill(r.x, y, r.w, NOTE_H, hex(t.warn).with_alpha(0.15));
            d.ui_text(&n, r.x + PAD, style::center_y(y, NOTE_H, 18.0), r.w - 2.0 * PAD, 18.0, hex(t.warn));
            y += NOTE_H;
        }

        // Riga della richiesta: metodo (elenco a discesa), URL (campo), Invia (primario).
        let req = self.req().cloned().unwrap_or_else(Request::new);
        let method = if req.method.is_empty() { "GET".to_string() } else { req.method.clone() };
        let lh = style::INPUT_H.min(LINE_H - 12.0);
        let ly = style::center_y(y, LINE_H, lh);
        let mw = hf::METHODS.iter().map(|m| dropdown_w(d, m)).fold(84.0, f32::max);
        let mr = Rect::new(r.x + PAD, ly, mw, lh);
        self.dropdown(d, t, Hit::Method, mr, &method, method_color(t, &method), hover);
        let sending = matches!(self.net, Net::Sending(_));
        let send_label = if sending { "Annulla" } else { "Invia" };
        let sw = Self::icon_btn_w(d, send_label, !sending).max(80.0);
        let sr = Rect::new(r.x + r.w - PAD - sw, ly, sw, lh);
        let (send_code, send_look) = if sending { (glyph::STOP, Style::Normal) } else { (glyph::SEND, Style::Primary) };
        self.button_icon(d, t, Hit::Send, sr, send_code, send_label, send_look, hover);
        let ur = Rect::new(mr.x + mw + 6.0, ly, (sr.x - mr.x - mw - 12.0).max(40.0), lh);
        self.draw_field(d, t, Hit::Url, ur, &req.url, "URL (es. https://api.example.com/users)", &vars, true, hover);
        y += LINE_H;

        // Schede della richiesta: pillole, filo `border` sotto la fascia.
        let counts = |tab: Tab| -> usize {
            match tab {
                Tab::Params => hf::query_params(&req.url).len(),
                Tab::Headers => req.headers.len(),
                Tab::Vars => self.file.vars.len(),
                _ => 0,
            }
        };
        let labels: Vec<String> = Tab::ALL.iter().map(|&tb| if counts(tb) > 0 { format!("{} ({})", tr(tb.label()), counts(tb)) } else { tr(tb.label()).to_string() }).collect();
        let widths: Vec<f32> = labels.iter().map(|l| d.r.ui_text_width(l)).collect();
        let short = style::pill_row_w(&widths) > r.w - 2.0 * PAD;
        let tabs: Vec<(Hit, String, bool)> = Tab::ALL.iter().zip(labels).map(|(&tb, l)| (Hit::Tab(tb), if short { tb.short().to_string() } else { l }, tb == self.tab)).collect();
        self.pills(d, t, r.x + PAD, y, &tabs, hover);
        widgets::rule(d, t, r.x, y + TABS_H - 1.0, r.w, 1.0);
        y += TABS_H;

        // Divisore fra Request e Response.
        let min_top = y + 70.0;
        let max_top = (r.y + r.h - 110.0).max(min_top);
        let div_y = (r.y + self.split * r.h).clamp(min_top, max_top);
        let content = Rect::new(r.x, y, r.w, (div_y - y).max(0.0));
        self.hit(Hit::Content, content);
        d.push_clip(content.x, content.y, content.w, content.h);
        match self.tab {
            Tab::Params | Tab::Headers | Tab::Vars => self.draw_table(d, t, content, &vars, hover),
            Tab::Auth => self.draw_auth(d, t, content, &req, &vars, hover),
            Tab::Body => self.draw_body(d, t, et, content, &req, focused, hover, zoom),
            Tab::Soap => self.draw_soap(d, t, content, &req, hover),
        }
        d.pop_clip();
        let dr = Rect::new(r.x, div_y, r.w, DIV_H);
        let hot = self.drag == Drag::Divider || over(hover, dr);
        d.fill(dr.x, dr.y, dr.w, dr.h, hex(o.pane));
        let line = style::divider_line(dr, hot);
        d.fill(line.x, line.y, line.w, line.h, hex(if hot { t.accent } else { o.border }));
        self.hit(Hit::Divider, dr);

        self.draw_response(d, t, et, Rect::new(r.x, div_y + DIV_H, r.w, (r.y + r.h - div_y - DIV_H).max(0.0)), focused, hover, zoom);
        // Suggerimento sulla variabile sotto il mouse nell'URL.
        if let Some((hx, hy)) = hover
            && self.hit_at(hx, hy) == Some(Hit::Url)
            && self.field.as_ref().is_none_or(|f| f.target != Target::Url)
        {
            let v = ((hx - ur.x - 8.0) / self.cw).max(0.0) as usize;
            let at = col_at(&req.url, v);
            if let Some((_, _, name)) = hf::var_spans(&req.url).into_iter().find(|(s, e, _)| (*s..*e).contains(&at)) {
                let (text, color) = match hf::lookup(&name, &vars) {
                    Some(v) => (format!("{name} = {v}"), t.fg),
                    None => (fill("«{}» non definita", &[&name]), t.err),
                };
                let w = (d.r.ui_text_width(&text) + 16.0).min(r.w - 2.0 * PAD);
                let tx = hx.min(r.x + r.w - PAD - w).max(r.x + PAD);
                let tip = Rect::new(tx, ur.y + ur.h + 4.0, w, 24.0);
                widgets::surface(d, t, tip, style::Surface::Tooltip);
                d.ui_text(&text, tip.x + 8.0, style::center_y(tip.y, tip.h, 18.0), w - 12.0, 18.0, hex(color));
            }
        }
        d.pop_clip();
    }

    /// Tabella chiave/valore (Params, Header, Variabili): intestazione 11 DIP Semibold, righe da
    /// [`ROW_H`] col filo `border` sotto e `hoverPane` arrotondato sotto il mouse, celle che
    /// diventano campi condivisi in modifica.
    fn draw_table(&mut self, d: &mut Draw, t: &Theme, c: Rect, vars: &BTreeMap<String, String>, hover: Hover) {
        let o = widgets::tones(t);
        let rows = self.rows(self.tab);
        let editing_new = self.field.as_ref().is_some_and(|f| matches!(f.target, Target::Cell { tab, row, .. } if tab == self.tab && row >= rows.len()));
        let n = rows.len() + editing_new as usize;
        let total = 24.0 + (n + 1) as f32 * ROW_H + 40.0;
        self.req_max_scroll = (total - c.h).max(0.0);
        self.req_scroll = self.req_scroll.clamp(0.0, self.req_max_scroll);
        let x0 = c.x + PAD;
        let w = c.w - 2.0 * PAD;
        let kw = (w * 0.38).max(80.0);
        let vw = (w - kw - DEL_W).max(40.0);
        let mut y = c.y + 6.0 - self.req_scroll;
        let (kl, vl) = if self.tab == Tab::Vars { ("Nome", "Valore") } else { ("Chiave", "Valore") };
        d.ui_text_as(tr(kl), x0 + 8.0, y, kw, 18.0, hex(o.section), style::FONT_SMALL, true);
        d.ui_text_as(tr(vl), x0 + kw + 8.0, y, vw, 18.0, hex(o.section), style::FONT_SMALL, true);
        y += 22.0;
        let clip = |r: Rect| -> Option<Rect> {
            let top = r.y.max(c.y);
            let bot = (r.y + r.h).min(c.y + c.h);
            (bot > top).then(|| Rect::new(r.x, top, r.w, bot - top))
        };
        for i in 0..n {
            let (k, v) = rows.get(i).cloned().unwrap_or_default();
            let row = Rect::new(x0, y, w, ROW_H - 1.0);
            if over(hover, row) && let Some(hr) = clip(row) {
                d.fill_round(hr.x, hr.y, hr.w, hr.h, style::RADIUS_CONTROL, hex(o.hover_pane));
            }
            widgets::rule(d, t, x0, y + ROW_H - 1.0, w, 1.0);
            if let Some(kr) = clip(Rect::new(x0, y + 1.0, kw - 2.0, ROW_H - 3.0)) {
                self.draw_field(d, t, Hit::Cell { row: i, col: 0 }, kr, &k, "", vars, false, hover);
            }
            if let Some(vr) = clip(Rect::new(x0 + kw, y + 1.0, vw - 2.0, ROW_H - 3.0)) {
                self.draw_field(d, t, Hit::Cell { row: i, col: 1 }, vr, &v, "", vars, false, hover);
            }
            if i < rows.len()
                && let Some(xr) = clip(Rect::new(x0 + kw + vw, y + 2.0, DEL_W - 4.0, ROW_H - 5.0))
            {
                // «✕» di eliminazione: sotto il mouse fondo `border` (si stacca dall'hover della
                // riga) e glifo rosso, perché l'azione è distruttiva.
                let hot = over(hover, xr);
                widgets::close_glyph(d, t, xr, crate::entity::style::glyph::Zone::Pane, hot);
                self.hit(Hit::DelRow(i), xr);
            }
            y += ROW_H;
        }
        if !editing_new && let Some(ar) = clip(Rect::new(x0, y + 4.0, Self::icon_btn_w(d, "Aggiungi", false), ROW_H - 6.0)) {
            self.button_icon(d, t, Hit::AddRow, ar, glyph::ADD, "Aggiungi", Style::Normal, hover);
        }
        y += ROW_H + 6.0;
        if self.tab == Tab::Vars {
            let info = match (&self.env, self.envs.files.first()) {
                (Some(e), Some(f)) => fill("Ambiente «{}»: {} variabili da {}", &[e, &self.envs.vars(e).len().to_string(), &f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()]),
                (None, Some(_)) => tr("Nessun ambiente scelto (menu «Ambiente» in alto).").to_string(),
                _ => tr("Nessun http-client.env.json: si crea dal menu «Ambiente».").to_string(),
            };
            d.ui_text(&info, x0, y, w, 18.0, hex(crate::entity::style::secondary(t)));
        } else if self.tab == Tab::Params && rows.is_empty() {
            d.ui_text("I parametri si leggono e scrivono nella query dell'URL.", x0, y, w, 18.0, hex(crate::entity::style::secondary(t)));
        }
    }

    fn draw_auth(&mut self, d: &mut Draw, t: &Theme, c: Rect, req: &Request, vars: &BTreeMap<String, String>, hover: Hover) {
        self.req_max_scroll = 0.0;
        let auth = hf::auth(&req.headers);
        let kind = match auth {
            Auth::None => 0,
            Auth::Basic { .. } => 1,
            Auth::Bearer { .. } => 2,
            Auth::Other(_) => 3,
        };
        let mut x = c.x + PAD;
        let y = c.y + 8.0;
        for (k, label) in [(0u8, "Nessuna"), (1, "Basic"), (2, "Bearer")] {
            let w = bw(d, label);
            self.choice(d, t, Hit::AuthKind(k), Rect::new(x, y, w, 26.0), label, k == kind, hover);
            x += w + 4.0;
        }
        let mut y = y + 38.0;
        let lw = 90.0;
        let fw = (c.w - 2.0 * PAD - lw).max(60.0);
        let row = |s: &mut Self, d: &mut Draw, label: &str, h: Hit, value: &str, y: f32| {
            d.ui_text(label, c.x + PAD, style::center_y(y, style::INPUT_H, 18.0), lw, 18.0, hex(crate::entity::style::secondary(t)));
            s.draw_field(d, t, h, Rect::new(c.x + PAD + lw, y, fw, style::INPUT_H), value, "", vars, true, hover);
        };
        match &auth {
            Auth::Basic { user, pass } => {
                row(self, d, "Utente", Hit::AuthUser, user, y);
                y += 34.0;
                row(self, d, "Password", Hit::AuthPass, pass, y);
                y += 38.0;
                d.ui_text("Scritto come «Authorization: Basic utente password», codificato in base64 all'invio.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
            }
            Auth::Bearer { token } => {
                row(self, d, "Token", Hit::Token, token, y);
                y += 38.0;
                d.ui_text("Scritto come «Authorization: Bearer token»; puoi usare {{variabili}}.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
            }
            Auth::Other(v) => {
                d.ui_text(&fill("Header Authorization personalizzato: {}", &[v]), c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
            }
            Auth::None => {
                d.ui_text("Nessuna autenticazione.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_body(&mut self, d: &mut Draw, t: &Theme, et: &Theme, c: Rect, req: &Request, focused: bool, hover: Hover, zoom: f32) {
        self.req_max_scroll = 0.0;
        let kind = BodyKind::of(req.header("Content-Type"), &req.body);
        let mut x = c.x + PAD;
        let y = c.y + 6.0;
        for k in BodyKind::ALL {
            let label = tr(k.label());
            let w = bw(d, label);
            self.choice(d, t, Hit::BodyKind(k), Rect::new(x, y, w, 24.0), label, k == kind, hover);
            x += w + 4.0;
        }
        if matches!(kind, BodyKind::Json | BodyKind::Xml) {
            let w = Self::icon_btn_w(d, "Formatta", false);
            self.button_icon(d, t, Hit::Format, Rect::new(c.x + c.w - PAD - w, y, w, 24.0), glyph::FORMAT, "Formatta", Style::Normal, hover);
        }
        // Area di testo: ricaricata dal modello se non la si sta modificando.
        let want = (self.index, req.body.clone());
        let lang = if soap::version(&req.headers).is_some() { Lang::Html } else { body_lang(kind) };
        if self.focus != Focus::Body && self.body_src.as_ref() != Some(&want) {
            self.body.replace_text(&req.body, lang);
            self.body_src = Some(want);
        }
        self.body.lang = lang;
        let area = Rect::new(c.x, y + 32.0, c.w, (c.y + c.h - y - 32.0).max(0.0));
        widgets::rule(d, t, area.x, area.y - 1.0, area.w, 1.0);
        self.body.draw_area(d, area, t, et, focused && self.focus == Focus::Body, hover, zoom);
        self.hit(Hit::BodyText, area);
    }

    fn draw_soap(&mut self, d: &mut Draw, t: &Theme, c: Rect, req: &Request, hover: Hover) {
        let o = widgets::tones(t);
        let current = soap::version(&req.headers);
        let mut x = c.x + PAD;
        let mut y = c.y + 8.0 - self.req_scroll;
        for v in [Version::V11, Version::V12] {
            let w = bw(d, v.label());
            self.choice(d, t, Hit::Soap(v), Rect::new(x, y, w, 26.0), v.label(), current == Some(v), hover);
            x += w + 4.0;
        }
        let w = Self::icon_btn_w(d, "Importa WSDL…", false);
        self.button_icon(d, t, Hit::ImportWsdl, Rect::new((x + 12.0).max(c.x + c.w - PAD - w), y, w, 26.0), glyph::IMPORT, "Importa WSDL…", Style::Normal, hover);
        y += 36.0;
        let info = match (current, soap::action(&req.headers)) {
            (Some(v), Some(a)) if !a.is_empty() => fill("{} · azione «{}»", &[v.label(), &a]),
            (Some(v), _) => v.label().to_string(),
            (None, _) => tr("Non è una richiesta SOAP: scegli la versione o importa un WSDL.").to_string(),
        };
        d.ui_text(&info, c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
        y += 26.0;
        let mut total = 70.0;
        if self.wsdl_loading.is_some() {
            d.ui_text("Caricamento del WSDL…", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
        } else if let Some((src, res)) = &self.wsdl {
            let (src, res) = (src.clone(), res.clone());
            d.ui_text(&src, c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)).with_alpha(0.8));
            y += 24.0;
            match res {
                Err(e) => d.ui_text(&e, c.x + PAD, y, c.w - 2.0 * PAD, 40.0, hex(t.err)),
                Ok(ops) => {
                    d.ui_text("Operazioni (clic: genera busta, header e URL):", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
                    y += 24.0;
                    for (i, op) in ops.iter().enumerate() {
                        // Riga d'elenco: raggio 4, `hoverPane` sotto il mouse.
                        let rr = Rect::new(c.x + PAD, y, c.w - 2.0 * PAD, 26.0);
                        if over(hover, rr) {
                            d.fill_round(rr.x, rr.y, rr.w, rr.h, style::RADIUS_CONTROL, hex(o.hover_pane));
                        }
                        let params = if op.params.is_empty() { String::new() } else { format!("({})", op.params.join(", ")) };
                        let ty = style::center_y(rr.y, rr.h, 18.0);
                        d.ui_text(&op.name, rr.x + 8.0, ty, rr.w * 0.4, 18.0, hex(t.fg));
                        d.ui_text(&params, rr.x + rr.w * 0.4, ty, rr.w * 0.6 - 8.0, 18.0, hex(crate::entity::style::secondary(t)));
                        if rr.y + rr.h > c.y && rr.y < c.y + c.h {
                            self.hit(Hit::Op(i), rr);
                        }
                        y += 28.0;
                    }
                    total += 48.0 + ops.len() as f32 * 28.0;
                }
            }
        } else {
            d.ui_text("«Importa WSDL…» legge le operazioni del servizio da un URL (…?WSDL) o da un file.", c.x + PAD, y, c.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
        }
        self.req_max_scroll = (total + 40.0 - c.h).max(0.0);
    }

    /// Pannello della risposta: riga di riepilogo e schede su fondo `chrome` (filo `border`
    /// sotto), testo della risposta sul fondo del pane.
    #[allow(clippy::too_many_arguments)]
    fn draw_response(&mut self, d: &mut Draw, t: &Theme, et: &Theme, r: Rect, focused: bool, hover: Hover, zoom: f32) {
        if r.h <= 0.0 {
            return;
        }
        let o = widgets::tones(t);
        let show_tabs = matches!(self.net, Net::Done(_));
        let head_h = SUM_H + if show_tabs { TABS_H } else { 0.0 };
        d.fill(r.x, r.y, r.w, head_h.min(r.h), hex(o.chrome));
        widgets::rule(d, t, r.x, r.y + head_h - 1.0, r.w, 1.0);
        let ty = style::center_y(r.y, SUM_H, 18.0);
        let bh = SUM_H - 8.0;
        let by = style::center_y(r.y, SUM_H, bh);
        let mut right = r.x + r.w - PAD;
        match &self.net {
            Net::Idle => d.ui_text("Premi «Invia» (Ctrl+Invio) per vedere la risposta.", r.x + PAD, ty, r.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t))),
            Net::Sending(_) => {
                d.fill(r.x, r.y, r.w * 0.35, 2.0, hex(t.accent));
                d.ui_text("Invio in corso…", r.x + PAD, ty, r.w - 2.0 * PAD, 18.0, hex(crate::entity::style::secondary(t)));
            }
            Net::Failed(_) => {
                d.ui_text_as(tr("Errore"), r.x + PAD, ty, r.w - 2.0 * PAD, 18.0, hex(t.err), style::FONT_BODY, true);
                // «Copia errore»: il testo è anche selezionabile e Ctrl+C lo copia.
                let label = "Copia errore";
                let w = Self::icon_btn_w(d, label, false);
                self.button_icon(d, t, Hit::Copy, Rect::new(right - w, by, w, bh), glyph::COPY, label, Style::Normal, hover);
            }
            Net::Done(resp) => {
                let (status, reason, ms, size, n) = (resp.status, resp.reason.clone(), resp.elapsed_ms, resp.body.len(), resp.headers.len());
                // Stato (Semibold, nel colore del codice), tempo e dimensione sulla stessa riga.
                let s = format!("{status} {reason}");
                d.ui_text_as(&s, r.x + PAD, ty, r.w * 0.4, 18.0, hex(status_color(t, status)), style::FONT_BODY, true);
                let mut x = r.x + PAD + d.r.ui_text_width_as(&s, style::FONT_BODY, true).min(r.w * 0.4) + 16.0;
                for part in [format!("{ms} ms"), size_text(size)] {
                    d.ui_text(&part, x, ty, 100.0, 18.0, hex(crate::entity::style::secondary(t)));
                    x += d.r.ui_text_width(&part) + 14.0;
                }
                let copy_label = if status >= 400 { "Copia errore" } else { "Copia" };
                for (h, code, label) in [(Hit::SaveResp, glyph::SAVE, "Salva risposta…"), (Hit::Copy, glyph::COPY, copy_label)] {
                    let w = Self::icon_btn_w(d, label, false);
                    if right - w < x {
                        break;
                    }
                    right -= w;
                    self.button_icon(d, t, h, Rect::new(right, by, w, bh), code, label, Style::Normal, hover);
                    right -= 6.0;
                }
                // Schede della risposta.
                let tabs: Vec<(Hit, String, bool)> = [(RespTab::Body, tr("Body").to_string()), (RespTab::Headers, format!("{} ({n})", tr("Header"))), (RespTab::Raw, tr("Grezzo").to_string())]
                    .into_iter()
                    .map(|(tb, l)| (Hit::RespTab(tb), l, tb == self.resp_tab))
                    .collect();
                self.pills(d, t, r.x + PAD, r.y + SUM_H, &tabs, hover);
            }
        }
        let top = r.y + head_h;
        let area = Rect::new(r.x, top, r.w, (r.y + r.h - top).max(0.0));
        if matches!(self.net, Net::Done(_) | Net::Failed(_)) && area.h > 0.0 {
            self.resp.draw_area(d, area, t, et, focused && self.focus == Focus::Resp, hover, zoom);
            self.hit(Hit::RespText, area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::theme::THEMES;

    #[test]
    fn status_colors_unchanged() {
        let t = &THEMES[0];
        assert_eq!(status_color(t, 200), t.ok);
        assert_eq!(status_color(t, 299), t.ok);
        assert_eq!(status_color(t, 301), t.warn);
        assert_eq!(status_color(t, 404), t.err);
        assert_eq!(status_color(t, 500), t.err);
        assert_eq!(status_color(t, 100), t.err);
    }

    #[test]
    fn method_colors_unchanged() {
        let t = &THEMES[0];
        assert_eq!(method_color(t, "GET"), t.ok);
        assert_eq!(method_color(t, "POST"), t.warn);
        assert_eq!(method_color(t, "DELETE"), t.err);
        assert_eq!(method_color(t, "OPTIONS"), t.terminal.ansi[6]);
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(size_text(512), "512 B");
        assert!(size_text(2048).starts_with("2"));
        assert!(size_text(2048).ends_with(" KB"));
        assert!(size_text(3 * 1048576).ends_with(" MB"));
    }
}
