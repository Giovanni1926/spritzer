//! Visualizzatore PDF a pagine continue, in sola lettura, dentro una tab dell'explorer.
//!
//! Il documento si apre in background con [`PdfAssets`] (worker dedicato, mai sul thread UI): la
//! tab compare subito con «Caricamento…» e si aggiorna al risveglio `Wake::Pdf`. Le regole pure
//! di impaginazione, zoom, scorrimento e pagina visibile stanno in [`crate::entity::pdf_view`];
//! qui stanno lo stato della tab, le richieste delle pagine visibili, il disegno delle pagine
//! (raster scalato nel rettangolo della pagina) con i segnaposto e gli errori leggibili, la
//! scrollbar verticale/orizzontale, il cursore dello zoom nella barra di stato e le scorciatoie.
//!
//! Le pagine sono immagini: niente selezione, copia o ricerca del testo. Il file non viene mai
//! modificato.

use super::editor::{Btn, KeyOut, HEADER_H, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::pdf_assets::{PageState, PdfAssets, Status};
use crate::boundary::ui::scrollbar::{Bar, Hit};
use crate::control::input::Waker;
use crate::entity::geom::Rect;
use crate::entity::pdf_view::{self, Document, Layout, LayoutConfig, View, ZOOM_STEP};
#[cfg(test)]
use crate::entity::pdf_view::PageSize;
use crate::entity::theme::Theme;
use crate::entity::workdoc::ViewState;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Estensione dei file aperti nel visualizzatore PDF (maiuscole indifferenti).
pub fn is_pdf(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Spessore della traccia delle scrollbar (come l'immagine e l'editor).
const BAR: f32 = 10.0;
/// Corsa del cursore dello zoom nella barra di stato, raggio del pollice oltre gli estremi,
/// larghezza della casella della percentuale e spazio fra cursore e percentuale (come in `image.rs`).
const SLIDER_W: f32 = 120.0;
const SLIDER_PAD: f32 = 6.0;
const SLIDER_SLOT: f32 = 44.0;
const SLIDER_GAP: f32 = 8.0;

pub struct PdfViewer {
    pub path: PathBuf,
    /// Documento e worker delle pagine (assente nei test della geometria, che usano doc e stati finti).
    assets: Option<PdfAssets>,
    /// Metadati pronti (dimensione DIP di ogni pagina), presi da `assets`.
    doc: Option<Arc<Document>>,
    /// Errore di apertura del documento (file non PDF, corrotto, password, API non disponibile…).
    error: Option<String>,
    view: View,
    layout: Option<Layout>,
    /// Corpo del pannello all'ultimo disegno (per rotella, pagine, scrollbar e pan).
    body: Rect,
    /// Ultimo stato noto di ogni pagina richiesta (durante la vista corrente).
    page_states: HashMap<usize, PageState>,
    /// Scorrimento e pagina da ripristinare appena documento e area sono noti (per file/workspace).
    restore: Option<(f32, f32, usize)>,
    /// Il cursore dello zoom ha il fuoco della tastiera (frecce, Home/Fine).
    slider_focused: bool,
}

impl PdfViewer {
    /// Apre il documento in background: la tab compare subito in caricamento, il worker sveglia
    /// la UI con `Wake::Pdf` quando i metadati o una pagina sono pronti.
    pub fn open(path: &Path, waker: Waker) -> Self {
        Self {
            path: path.to_path_buf(),
            assets: Some(PdfAssets::open(path.to_path_buf(), waker)),
            doc: None,
            error: None,
            view: View::new(),
            layout: None,
            body: Rect::new(0.0, 0.0, 0.0, 0.0),
            page_states: HashMap::new(),
            restore: None,
            slider_focused: false,
        }
    }

    /// Zoom corrente (1 = 100%).
    pub fn zoom(&self) -> f32 {
        self.view.zoom()
    }

    /// Scorrimento corrente in DIP.
    #[cfg(test)]
    pub(super) fn scroll(&self) -> (f32, f32) {
        self.view.scroll()
    }

    /// True finché il documento non è pronto (o non è fallita l'apertura): indicatore sulla tab.
    pub fn is_loading(&self) -> bool {
        self.doc.is_none()
            && self.error.is_none()
            && self.assets.as_ref().is_none_or(|a| matches!(a.status(), Status::Loading))
    }

    /// Documento pronto, se i metadati sono già arrivati.
    #[cfg(test)]
    pub(super) fn document(&self) -> Option<&Arc<Document>> {
        self.doc.as_ref()
    }

    /// Errore di apertura del documento, se c'è.
    #[cfg(test)]
    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Ripristina scorrimento e pagina (es. tab riaperta o ritorno nel workspace).
    pub fn set_restore(&mut self, scroll_x: f32, scroll_y: f32, page: usize) {
        self.restore = Some((scroll_x, scroll_y, page));
        let _ = self.ensure_layout();
    }

    /// Posizione di lettura da ricordare per il workspace: scorrimento in DIP e pagina visibile.
    pub fn view_state(&self) -> ViewState {
        let (scroll_x, scroll_y) = self.view.scroll();
        ViewState { scroll_x, scroll_y, page: self.visible_page_index(), ..ViewState::default() }
    }

    /// Indice (0-based) della pagina visibile, o quella da ripristinare finché il layout non c'è.
    fn visible_page_index(&self) -> usize {
        if let Some(layout) = &self.layout {
            let (_, sy) = self.view.scroll();
            if let Some(page) = layout.visible_page(sy) {
                return page;
            }
        }
        self.restore.map_or(0, |(_, _, page)| page)
    }

    /// Numero della pagina visibile (1-based) e totale delle pagine, se il documento è pronto.
    pub fn page_number(&self) -> Option<(usize, usize)> {
        let doc = self.doc.as_ref()?;
        let total = doc.len();
        if total == 0 {
            return None;
        }
        let page = self.visible_page_index().min(total - 1);
        Some((page + 1, total))
    }

    /// Applica lo stato del documento arrivato dal worker.
    fn apply_status(&mut self, status: Status) {
        match status {
            Status::Loading => {}
            Status::Ready(doc) => {
                let changed = self.doc.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &doc));
                if changed {
                    self.doc = Some(doc);
                    self.page_states.clear();
                    self.layout = None;
                }
                self.error = None;
            }
            Status::Failed(message) => {
                self.doc = None;
                self.error = Some(message);
                self.page_states.clear();
                self.layout = None;
            }
        }
    }

    fn refresh_status(&mut self) {
        let status = self.assets.as_ref().map(|a| a.status());
        if let Some(status) = status {
            self.apply_status(status);
        }
    }

    fn slider_rail(&self, r: Rect) -> Rect {
        let (_, _, status) = self.areas(r);
        let x = status.x + status.w - 12.0 - SLIDER_SLOT - SLIDER_GAP - SLIDER_W;
        Rect::new(x, status.y + status.h / 2.0 - 2.0, SLIDER_W, 4.0)
    }

    fn slider_hit_rect(&self, r: Rect) -> Rect {
        let rail = self.slider_rail(r);
        Rect::new(rail.x - SLIDER_PAD, rail.y - 8.0, rail.w + 2.0 * SLIDER_PAD, rail.h + 16.0)
    }

    /// Il punto è sul cursore dello zoom?
    pub fn slider_contains(&self, r: Rect, x: f32, y: f32) -> bool {
        self.slider_hit_rect(r).contains(x, y)
    }

    /// Pressione sul cursore dello zoom: dà il fuoco al cursore e restituisce lo scarto del
    /// pollice dal puntatore; un click sulla traccia porta subito lo zoom lì. `None` se fuori.
    pub fn slider_press(&mut self, r: Rect, x: f32, y: f32) -> Option<f32> {
        if !self.slider_contains(r, x, y) {
            return None;
        }
        self.slider_focused = true;
        let rail = self.slider_rail(r);
        let thumb_x = pdf_view::slider_thumb_x(self.zoom(), rail.x, rail.w);
        if (x - thumb_x).abs() <= SLIDER_PAD + 1.0 {
            return Some(x - thumb_x);
        }
        let z = pdf_view::slider_zoom_at(x, rail.x, rail.w);
        self.apply_zoom(z);
        Some(0.0)
    }

    /// Trascinamento del cursore dello zoom: la traccia dà lo zoom (scala logaritmica) e la
    /// vista resta ferma sul centro.
    pub fn slider_drag(&mut self, r: Rect, x: f32, off: f32) {
        let rail = self.slider_rail(r);
        let z = pdf_view::slider_zoom_at(x - off, rail.x, rail.w);
        self.apply_zoom(z);
    }

    /// Rettangolo del cursore per il tooltip.
    pub fn slider_tooltip_rect(&self, r: Rect, x: f32, y: f32) -> Option<Rect> {
        let hit = self.slider_hit_rect(r);
        hit.contains(x, y).then_some(hit)
    }

    /// Il cursore dello zoom ha il fuoco della tastiera.
    #[cfg(test)]
    pub(super) fn slider_focused(&self) -> bool {
        self.slider_focused
    }

    /// Toglie il fuoco al cursore dello zoom (click altrove o perdita della tastiera).
    pub fn blur(&mut self) {
        self.slider_focused = false;
    }

    /// Ricalcola il layout (adattamento, limiti di scorrimento) e applica l'eventuale ripristino.
    /// Restituisce false se il documento o l'area non sono ancora noti.
    fn ensure_layout(&mut self) -> bool {
        self.refresh_status();
        let Some(doc) = self.doc.clone() else {
            self.layout = None;
            return false;
        };
        if !(self.body.w > 0.0 && self.body.h > 0.0) {
            return false;
        }
        let old_zoom = self.layout.as_ref().map(|l| l.zoom());
        let layout = self.view.sync(&doc, self.body.w, self.body.h, LayoutConfig::default());
        let zoom_changed = old_zoom.is_some_and(|old| (old - layout.zoom()).abs() > 1e-4);
        self.layout = Some(layout);
        if zoom_changed {
            // Le pagine renderizzate a un altro zoom si richiedono alla nuova dimensione.
            self.page_states.clear();
        }
        if let Some((sx, sy, page)) = self.restore.take() {
            self.view.set_scroll(sx, sy);
            if let Some(layout) = &self.layout {
                self.view.clamp(layout);
                let total = doc.len();
                if total > 0 {
                    let want = page.min(total - 1);
                    if layout.visible_page(self.view.scroll().1) != Some(want) {
                        let y = layout.scroll_to_page(want);
                        let (x, _) = self.view.scroll();
                        self.view.set_scroll(x, y);
                        self.view.clamp(layout);
                    }
                }
            }
        }
        true
    }

    /// Chiede e aggiorna lo stato delle pagine visibili. Le richieste vanno una alla volta, con
    /// il focus del worker sulla pagina richiesta: appena pronta resta in `page_states` (anche se
    /// il worker poi sposta il focus) e si passa alla successiva, così ogni pagina visibile
    /// ottiene il proprio raster anche a zoom basso con più pagine a schermo. Il worker sveglia
    /// la UI a fine pagina (`Wake::Pdf`).
    fn sync_pages(&mut self) {
        if self.doc.is_none() {
            return;
        }
        let Some(layout) = self.layout.as_ref() else { return };
        let (sx, sy) = self.view.scroll();
        let visible = layout.visible_pages(sx, sy);
        self.page_states.retain(|page, _| visible.contains(page));
        let Some(assets) = self.assets.as_ref() else { return };
        let focus = layout.visible_page(sy).unwrap_or(0);
        let mut waiting = false;
        for &page in &visible {
            if matches!(self.page_states.get(&page), Some(PageState::Loading))
                && let Some(rect) = layout.page(page)
            {
                let state = assets.page_state(page, rect.w, rect.h);
                if matches!(state, PageState::Loading) {
                    waiting = true;
                } else {
                    self.page_states.insert(page, state);
                }
            }
        }
        if waiting {
            return;
        }
        let mut order = visible;
        order.sort_by_key(|page| (page.abs_diff(focus), *page));
        for page in order {
            if self.page_states.contains_key(&page) {
                continue;
            }
            let Some(rect) = layout.page(page) else { continue };
            if !(rect.w > 0.0 && rect.h > 0.0) {
                continue;
            }
            let state = assets.request_page_at(page, page, rect.w, rect.h);
            let loading = matches!(state, PageState::Loading);
            self.page_states.insert(page, state);
            if loading {
                break;
            }
        }
    }

    /// Barre di scorrimento del corpo, solo se il contenuto eccede lungo quell'asse.
    fn bars_in(&self, body: Rect) -> (Option<Bar>, Option<Bar>) {
        let Some(layout) = self.layout.as_ref() else { return (None, None) };
        let (sx, sy) = self.view.scroll();
        let vbar = Bar::new(true, Rect::new(body.x + body.w - BAR, body.y, BAR, body.h), body.h, layout.max_scroll_y(), sy);
        let hbar = Bar::new(false, Rect::new(body.x, body.y + body.h - BAR, body.w, BAR), body.w, layout.max_scroll_x(), sx);
        (vbar, hbar)
    }

    /// Il punto è sulla traccia di una scrollbar attiva?
    pub fn bar_contains(&self, r: Rect, x: f32, y: f32) -> bool {
        let (_, body, _) = self.areas(r);
        let (vbar, hbar) = self.bars_in(body);
        [vbar, hbar].into_iter().flatten().any(|b| b.on_track(x, y))
    }

    /// Pressione su una scrollbar: sul pollice restituisce `(verticale, scarto)` per il
    /// trascinamento; sulla traccia scorre di una pagina nella direzione del click. `None`
    /// anche fuori dalle barre.
    pub fn bar_press(&mut self, r: Rect, x: f32, y: f32) -> Option<(bool, f32)> {
        let (_, body, _) = self.areas(r);
        self.body = body;
        let _ = self.ensure_layout();
        let (vbar, hbar) = self.bars_in(body);
        let Some(layout) = self.layout.as_ref() else { return None };
        for (vertical, bar) in [(true, vbar), (false, hbar)] {
            let Some(bar) = bar else { continue };
            let Some(hit) = bar.press(x, y) else { continue };
            match hit {
                Hit::Thumb { off } => return Some((vertical, off)),
                Hit::Track { forward } => {
                    let s = bar.page(forward);
                    let (sx, sy) = self.view.scroll();
                    if vertical {
                        self.view.set_scroll(sx, s);
                    } else {
                        self.view.set_scroll(s, sy);
                    }
                    self.view.clamp(layout);
                    return None;
                }
            }
        }
        None
    }

    /// Trascinamento del pollice di una scrollbar: il puntatore meno lo scarto dà lo
    /// scorrimento lungo l'asse, limitato ai limiti della vista (anche fuori dall'area).
    pub fn bar_drag(&mut self, r: Rect, vertical: bool, off: f32, x: f32, y: f32) {
        let (_, body, _) = self.areas(r);
        self.body = body;
        let _ = self.ensure_layout();
        let (vbar, hbar) = self.bars_in(body);
        let Some(layout) = self.layout.as_ref() else { return };
        let Some(bar) = (if vertical { vbar } else { hbar }) else { return };
        let s = bar.drag(off, x, y);
        let (sx, sy) = self.view.scroll();
        if vertical {
            self.view.set_scroll(sx, s);
        } else {
            self.view.set_scroll(s, sy);
        }
        self.view.clamp(layout);
    }

    /// Identificativo hover (per ridisegnare) quando il punto è vicino al pollice di una barra.
    pub fn bar_hover_key(&self, r: Rect, x: f32, y: f32) -> Option<u32> {
        let (_, body, _) = self.areas(r);
        let (vbar, hbar) = self.bars_in(body);
        if vbar.is_some_and(|b| b.near_thumb(x, y)) {
            return Some(5);
        }
        if hbar.is_some_and(|b| b.near_thumb(x, y)) {
            return Some(6);
        }
        None
    }

    /// Pressione sul corpo della pagina (fuori da intestazione, barra di stato e scrollbar):
    /// da qui parte il trascinamento della vista.
    pub fn pan_start(&self, r: Rect, x: f32, y: f32) -> bool {
        let (_, body, _) = self.areas(r);
        if self.doc.is_none() || self.layout.is_none() || !body.contains(x, y) {
            return false;
        }
        let Some(layout) = self.layout.as_ref() else { return false };
        if layout.max_scroll_y() > 0.0 && x >= body.x + body.w - BAR {
            return false;
        }
        if layout.max_scroll_x() > 0.0 && y >= body.y + body.h - BAR {
            return false;
        }
        true
    }

    /// Trascinamento della vista: il contenuto segue il mouse di `(dx, dy)` DIP.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.scroll_delta(-dx, -dy);
    }

    /// Scorrimento di `(dx, dy)` DIP, limitato subito ai limiti del layout.
    fn scroll_delta(&mut self, dx: f32, dy: f32) {
        if let Some(layout) = &self.layout {
            self.view.scroll_by(dx, dy, layout);
        } else {
            let (x, y) = self.view.scroll();
            self.view.set_scroll(x + dx, y + dy);
        }
    }

    /// Pulsante sotto il punto (solo ✕ nell'intestazione).
    pub fn button_at(&self, r: Rect, x: f32, y: f32) -> Option<Btn> {
        self.button_rect_at(r, x, y).map(|(b, _)| b)
    }

    /// Come [`PdfViewer::button_at`], con il rettangolo del pulsante (per il tooltip).
    pub fn button_rect_at(&self, r: Rect, x: f32, y: f32) -> Option<(Btn, Rect)> {
        let (header, _, _) = self.areas(r);
        let b = self.close_btn(header);
        b.contains(x, y).then_some((Btn::Close, b))
    }

    fn areas(&self, r: Rect) -> (Rect, Rect, Rect) {
        let header = Rect::new(r.x, r.y, r.w, HEADER_H);
        let status = Rect::new(r.x, r.y + r.h - STATUS_H, r.w, STATUS_H);
        let body = Rect::new(r.x, r.y + HEADER_H, r.w, (status.y - r.y - HEADER_H).max(0.0));
        (header, body, status)
    }

    fn close_btn(&self, header: Rect) -> Rect {
        Rect::new(header.x + header.w - 32.0, header.y + 6.0, 26.0, header.h - 12.0)
    }

    /// Zoom reale portato a `zoom` mantenendo fermo il centro dell'area visibile.
    fn apply_zoom(&mut self, zoom: f32) -> f32 {
        if let Some(doc) = self.doc.clone()
            && self.body.w > 0.0
            && self.body.h > 0.0
        {
            self.view.zoom_to(
                zoom,
                self.body.w / 2.0,
                self.body.h / 2.0,
                &doc,
                self.body.w,
                self.body.h,
                LayoutConfig::default(),
            );
        } else {
            self.view.set_zoom(zoom);
        }
        let _ = self.ensure_layout();
        self.view.zoom()
    }

    /// Uno scatto di zoom in avanti (`Ctrl+=`), senza toccare editor e anteprima.
    pub fn zoom_in(&mut self) -> f32 {
        self.apply_zoom(self.view.zoom() * ZOOM_STEP)
    }

    /// Uno scatto di zoom indietro (`Ctrl+-`).
    pub fn zoom_out(&mut self) -> f32 {
        self.apply_zoom(self.view.zoom() / ZOOM_STEP)
    }

    /// Riadatta all'area (`Ctrl+0`).
    pub fn zoom_reset(&mut self) -> f32 {
        self.view.fit_area();
        let _ = self.ensure_layout();
        self.view.zoom()
    }

    /// `Ctrl+rotella` sul corpo: zooma attorno al puntatore `(x, y)`. True se il punto è del
    /// corpo (consuma l'evento anche se il documento non è ancora pronto).
    pub fn zoom_wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.body.contains(x, y) {
            return false;
        }
        if delta == 0 {
            return true;
        }
        let Some(doc) = self.doc.clone() else { return true };
        if !(self.body.w > 0.0 && self.body.h > 0.0) {
            return true;
        }
        let _ = self.ensure_layout();
        let factor = ZOOM_STEP.powf(delta as f32 / 120.0);
        let cfg = LayoutConfig::default();
        self.view.zoom_at(factor, x - self.body.x, y - self.body.y, &doc, self.body.w, self.body.h, cfg);
        let _ = self.ensure_layout();
        true
    }

    /// Rotella: scorre (Shift per l'orizzontale).
    pub fn wheel(&mut self, delta: i32, horizontal: bool) {
        let _ = self.ensure_layout();
        let d = -(delta as f32) / 120.0 * 60.0;
        if horizontal {
            self.scroll_delta(d, 0.0);
        } else {
            self.scroll_delta(0.0, d);
        }
    }

    /// Tasto premuto con il visualizzatore attivo.
    pub fn key(&mut self, vk: u16, ctrl: bool, _shift: bool, _alt: bool) -> KeyOut {
        if vk == 0x1B {
            return KeyOut::Blur;
        }
        if ctrl {
            // B, =, - e 0 restano all'app (prefix, impostazioni, zoom del PDF).
            return match vk {
                0x42 | 0xBC | 0xBB | 0xBD | 0x30 => KeyOut::Pass,
                _ => KeyOut::Done,
            };
        }
        let _ = self.ensure_layout();
        // Cursore dello zoom col fuoco: frecce su/giù e destra/sinistra cambiano lo zoom di uno
        // scatto, Home/Fine vanno agli estremi (10%/800%) invece di scorrere le pagine.
        if self.slider_focused {
            match vk {
                0x26 | 0x27 => {
                    self.apply_zoom(self.zoom() * ZOOM_STEP);
                    return KeyOut::Done;
                }
                0x28 | 0x25 => {
                    self.apply_zoom(self.zoom() / ZOOM_STEP);
                    return KeyOut::Done;
                }
                0x24 => {
                    self.apply_zoom(pdf_view::MIN_ZOOM);
                    return KeyOut::Done;
                }
                0x23 => {
                    self.apply_zoom(pdf_view::MAX_ZOOM);
                    return KeyOut::Done;
                }
                _ => {}
            }
        }
        match vk {
            0x21 => {
                if let Some(layout) = &self.layout {
                    self.view.page_up(layout);
                }
            }
            0x22 => {
                if let Some(layout) = &self.layout {
                    self.view.page_down(layout);
                }
            }
            0x26 => self.scroll_delta(0.0, -40.0),
            0x28 => self.scroll_delta(0.0, 40.0),
            0x25 => self.scroll_delta(-40.0, 0.0),
            0x27 => self.scroll_delta(40.0, 0.0),
            0x24 => self.view.home(),
            0x23 => {
                if let Some(layout) = &self.layout {
                    self.view.end(layout);
                }
            }
            _ => return KeyOut::Done,
        }
        KeyOut::Done
    }

    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        let (header, body, status) = self.areas(r);
        self.body = body;
        if self.ensure_layout() {
            self.sync_pages();
        }
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        // Intestazione: nome del file e ✕.
        d.fill(header.x, header.y, header.w, header.h, hex(t.bg));
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        d.ui_text(&name, header.x + 14.0, header.y + 9.0, header.w * 0.5, 18.0, hex(t.fg));
        let close = self.close_btn(header);
        let hovered = hover.is_some_and(|(x, y)| close.contains(x, y));
        let c = hex(if hovered { t.fg } else { t.muted });
        crate::boundary::ui::widgets::icon_button(
            d,
            t,
            close,
            crate::entity::style::glyph::CANCEL,
            crate::entity::style::glyph::Size::Header,
            crate::entity::style::glyph::Zone::Chrome,
            hovered,
            c,
        );

        // Corpo: pagine visibili (o segnaposto/errore del documento).
        d.push_clip(body.x, body.y, body.w, body.h);
        d.fill(body.x, body.y, body.w, body.h, hex(t.bg));
        let center = (body.x + body.w / 2.0, body.y + body.h / 2.0);
        if let Some(err) = &self.error {
            let w2 = d.r.ui_text_width(err).min((body.w - 48.0).max(0.0));
            d.ui_text(err, center.0 - w2 / 2.0, center.1 - 10.0, w2, 20.0, hex(t.err));
        } else if self.doc.is_none() {
            let label = crate::entity::i18n::tr("Caricamento…");
            let w2 = d.r.ui_text_width(label);
            d.ui_text(label, center.0 - w2 / 2.0, center.1 - 10.0, w2, 20.0, hex(crate::entity::style::secondary(t)));
        } else if let Some(layout) = &self.layout {
            let (sx, sy) = self.view.scroll();
            let border = crate::entity::style::tones(t).border;
            for (page, pr) in layout.visible_page_screen(sx, sy) {
                let x = body.x + pr.x;
                let y = body.y + pr.y;
                d.fill(x, y, pr.w, pr.h, hex(t.surface));
                match self.page_states.get(&page) {
                    Some(PageState::Ready(raster)) => {
                        d.image(raster, x, y, pr.w, pr.h, 1.0);
                    }
                    Some(PageState::Failed(message)) => {
                        d.outline(x, y, pr.w, pr.h, hex(t.err).with_alpha(0.6), 1.0);
                        let w = (pr.w - 16.0).max(0.0);
                        if w > 0.0 && pr.h >= 20.0 {
                            d.ui_text(message, x + 8.0, y + (pr.h - 20.0) / 2.0, w, 20.0, hex(t.err));
                        }
                    }
                    _ => {
                        let label = crate::entity::i18n::tr("Caricamento…");
                        let w = (pr.w - 16.0).max(0.0);
                        if w > 0.0 && pr.h >= 20.0 {
                            let lw = d.r.ui_text_width(label).min(w);
                            d.ui_text(label, x + (pr.w - lw) / 2.0, y + (pr.h - 20.0) / 2.0, lw, 20.0, hex(crate::entity::style::secondary(t)));
                        }
                    }
                }
                d.outline(x, y, pr.w, pr.h, hex(border), 1.0);
            }
            // Scrollbar trascinabili a tema, coerenti con i limiti della vista.
            let (vbar, hbar) = self.bars_in(body);
            for b in [vbar, hbar].into_iter().flatten() {
                b.draw(d, t, hover);
            }
        }
        d.pop_clip();

        // Barra di stato: «pagina N di M» a sinistra, cursore dello zoom e percentuale reale a
        // destra.
        d.fill(status.x, status.y, status.w, status.h, hex(t.bg));
        let rail = self.slider_rail(r);
        if let Some((page, total)) = self.page_number() {
            let label = crate::entity::i18n::fill("pagina {} di {}", &[&page.to_string(), &total.to_string()]);
            let lw = d.r.ui_text_width(&label);
            let max_w = (rail.x - SLIDER_PAD - 16.0 - (status.x + 12.0)).max(0.0);
            d.ui_text(&label, status.x + 12.0, status.y + 3.0, lw.min(max_w), status.h, hex(crate::entity::style::secondary(t)));
        }
        let hit = self.slider_hit_rect(r);
        let hover_slider = hover.is_some_and(|(x, y)| hit.contains(x, y));
        let frac = pdf_view::zoom_to_fraction(self.zoom());
        crate::boundary::ui::widgets::slider(d, t, rail, frac, hover_slider, self.slider_focused);
        let pct = format!("{:.0}%", self.zoom() * 100.0);
        let pw = d.r.ui_text_width(&pct);
        let pct_x = status.x + status.w - 12.0 - SLIDER_SLOT + (SLIDER_SLOT - pw).max(0.0);
        let pct_col = if self.slider_focused || hover_slider { t.fg } else { t.muted };
        d.ui_text(&pct, pct_x, status.y + 3.0, pw + 4.0, status.h, hex(pct_col));
        d.pop_clip();
    }
}

#[cfg(test)]
impl PdfViewer {
    /// Visualizzatore di prova senza worker né file reali.
    pub(super) fn test_empty(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            assets: None,
            doc: None,
            error: None,
            view: View::new(),
            layout: None,
            body: Rect::new(0.0, 0.0, 0.0, 0.0),
            page_states: HashMap::new(),
            restore: None,
            slider_focused: false,
        }
    }

    pub(super) fn set_test_document(&mut self, doc: Document) {
        self.apply_status(Status::Ready(Arc::new(doc)));
    }

    /// Stacca il worker reale e lo stato asincrono nei test che provano l'integrazione
    /// nell'explorer: documento e area si impostano poi in modo deterministico.
    pub(super) fn detach_assets_for_test(&mut self) {
        self.assets = None;
        self.error = None;
        self.doc = None;
        self.layout = None;
        self.page_states.clear();
    }

    /// Ricalcola il layout con l'area del documento `r` (senza richieste al worker).
    pub(super) fn set_test_area(&mut self, r: Rect) {
        let (_, body, _) = self.areas(r);
        self.body = body;
        let _ = self.ensure_layout();
    }

    /// Prepara il visualizzatore per i test della geometria: documento, zoom, scorrimento e area.
    pub(super) fn prepare_test(&mut self, r: Rect, pages: Vec<PageSize>, zoom: f32, scroll: (f32, f32)) {
        self.set_test_document(Document::new(pages));
        self.view.set_zoom(zoom);
        self.view.set_scroll(scroll.0, scroll.1);
        let (_, body, _) = self.areas(r);
        self.body = body;
        self.layout = None;
        let _ = self.ensure_layout();
    }

    pub(super) fn apply_status_for_test(&mut self, status: Status) {
        self.apply_status(status);
    }

    pub(super) fn set_page_state(&mut self, page: usize, state: PageState) {
        self.page_states.insert(page, state);
    }

    pub(super) fn page_state_of(&self, page: usize) -> Option<&PageState> {
        self.page_states.get(&page)
    }

    pub(super) fn layout_test(&self) -> Option<&Layout> {
        self.layout.as_ref()
    }

    pub(super) fn slider_rail_test(&self, r: Rect) -> Rect {
        self.slider_rail(r)
    }

    pub(super) fn body_test(&self, r: Rect) -> Rect {
        self.areas(r).1
    }

    pub(super) fn page_count_test(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::ui::scrollbar::Bar;
    use crate::entity::geom::Raster;
    use crate::entity::pdf_view::{PageSize, MAX_ZOOM};

    fn raster(w: u32, h: u32) -> Arc<Raster> {
        Arc::new(Raster { w, h, pixels: vec![255; (w * h * 4) as usize], scale: 1.0 })
    }

    fn viewer(pages: usize, zoom: f32, scroll: (f32, f32)) -> (PdfViewer, Rect) {
        let r = Rect::new(10.0, 20.0, 600.0, 420.0);
        let mut v = PdfViewer::test_empty(Path::new("prova.pdf"));
        v.prepare_test(r, vec![PageSize::new(600.0, 800.0); pages], zoom, scroll);
        (v, r)
    }

    #[test]
    fn estensione_pdf() {
        assert!(is_pdf(Path::new("a.pdf")));
        assert!(is_pdf(Path::new("A.PDF")));
        assert!(is_pdf(Path::new(r"C:\doc\manuale.PdF")));
        assert!(!is_pdf(Path::new("a.pdf.txt")));
        assert!(!is_pdf(Path::new("a.txt")));
        assert!(!is_pdf(Path::new("pdf")));
    }

    #[test]
    fn transizioni_loading_ready_failed() {
        let mut v = PdfViewer::test_empty(Path::new("prova.pdf"));
        assert!(v.is_loading());
        assert!(v.document().is_none() && v.error().is_none());

        v.apply_status_for_test(Status::Ready(Arc::new(Document::uniform(3, 600.0, 800.0))));
        assert!(!v.is_loading());
        assert_eq!(v.page_count_test(), 3);
        assert!(v.error().is_none());

        // Una pagina caricata e una fallita restano distinguibili.
        v.set_page_state(0, PageState::Loading);
        assert!(matches!(v.page_state_of(0), Some(PageState::Loading)));
        v.set_page_state(0, PageState::Ready(raster(16, 16)));
        assert!(matches!(v.page_state_of(0), Some(PageState::Ready(_))));
        v.set_page_state(1, PageState::Failed("rendering della pagina non riuscito".into()));
        assert!(matches!(v.page_state_of(1), Some(PageState::Failed(e)) if e.contains("rendering")));

        // Errore di apertura: sparisce il documento e le pagine vecchie.
        v.apply_status_for_test(Status::Failed("file non PDF".into()));
        assert!(!v.is_loading());
        assert!(v.document().is_none());
        assert_eq!(v.error(), Some("file non PDF"));
        assert!(v.page_state_of(0).is_none());
        assert!(v.page_number().is_none());
    }

    #[test]
    fn pagina_e_percentuale() {
        let (v, _) = viewer(3, 1.0, (0.0, 0.0));
        assert_eq!(v.page_number(), Some((1, 3)));
        assert_eq!(v.view_state().page, 0);
        assert!((v.zoom() - 1.0).abs() < 1e-4);
        // Una sola pagina: 1 di 1. Documento vuoto: niente numero.
        let mut empty = PdfViewer::test_empty(Path::new("vuoto.pdf"));
        empty.set_test_document(Document::default());
        empty.set_test_area(Rect::new(10.0, 20.0, 600.0, 420.0));
        assert_eq!(empty.page_number(), None);
    }

    #[test]
    fn vista_a_pagine_continue_e_pagina_visibile() {
        let (v, _) = viewer(3, 1.0, (0.0, 0.0));
        let l = v.layout_test().expect("layout");
        // Margine 24, pagina 600×800, spazio 12: la seconda pagina parte a 24+800+12 = 836.
        assert!((l.page(0).unwrap().y - 24.0).abs() < 1e-3);
        assert!((l.page(1).unwrap().y - 836.0).abs() < 1e-3);
        assert_eq!(l.pages_in_rect(Rect::new(0.0, 0.0, 600.0, 420.0)), vec![0]);
        assert_eq!(l.pages_in_rect(Rect::new(0.0, 800.0, 600.0, 100.0)), vec![0, 1]);
        assert_eq!(v.scroll(), (0.0, 0.0));
    }

    #[test]
    fn scorrimento_rotella_shift_rotella_e_pan() {
        let (mut v, r) = viewer(3, 1.0, (0.0, 0.0));
        let before = v.scroll().1;
        v.wheel(-120, false);
        assert!((v.scroll().1 - (before + 60.0)).abs() < 1e-3);
        v.wheel(120, false);
        assert!((v.scroll().1 - before).abs() < 1e-3);
        // Orizzontale: la pagina 600 sta in 600 di corpo con margine → non si scorre; a zoom
        // maggiore sì e Shift+rotella scorre di lato.
        v.set_restore(0.0, 0.0, 0);
        v.apply_zoom(2.0);
        let y = v.scroll().1;
        v.wheel(-120, true);
        assert!(v.scroll().0 > 0.0);
        assert!((v.scroll().1 - y).abs() < 1e-3);
        // Trascinamento: il contenuto segue il mouse.
        let (sx, sy) = v.scroll();
        let body = v.body_test(r);
        assert!(v.pan_start(r, body.x + 50.0, body.y + 50.0));
        v.pan(20.0, -10.0);
        assert!((v.scroll().0 - (sx - 20.0)).abs() < 1e-3);
        assert!((v.scroll().1 - (sy + 10.0)).abs() < 1e-3);
        // Limiti: non si esce dal contenuto.
        v.pan(-100000.0, -100000.0);
        let l = v.layout_test().unwrap();
        assert_eq!(v.scroll(), (l.max_scroll_x(), l.max_scroll_y()));
    }

    #[test]
    fn tastiera_pag_su_pag_giu_home_fine_frecce() {
        let (mut v, _) = viewer(4, 1.0, (0.0, 0.0));
        v.key(0x22, false, false, false); // PagGiù: seconda pagina
        assert!((v.scroll().1 - 836.0).abs() < 1e-3);
        assert_eq!(v.page_number(), Some((2, 4)));
        v.key(0x22, false, false, false);
        assert!((v.scroll().1 - (2.0 * 812.0 + 24.0)).abs() < 1e-3);
        v.key(0x21, false, false, false); // PagSu
        assert!((v.scroll().1 - 836.0).abs() < 1e-3);
        v.key(0x24, false, false, false); // Home
        assert_eq!(v.scroll().1, 0.0);
        v.key(0x23, false, false, false); // Fine
        let max = v.layout_test().unwrap().max_scroll_y();
        assert!((v.scroll().1 - max).abs() < 1e-3);
        v.key(0x24, false, false, false);
        v.key(0x28, false, false, false);
        assert!((v.scroll().1 - 40.0).abs() < 1e-3);
        v.key(0x26, false, false, false);
        assert_eq!(v.scroll().1, 0.0);
        v.key(0x27, false, false, false); // destra: 40 DIP verso il margine
        assert!((v.scroll().0 - 40.0).abs() < 1e-3);
        // Ctrl+=/-/0 restano all'app (Pass), Esc toglie la tastiera.
        assert_eq!(v.key(0xBB, true, false, false), KeyOut::Pass);
        assert_eq!(v.key(0xBD, true, false, false), KeyOut::Pass);
        assert_eq!(v.key(0x30, true, false, false), KeyOut::Pass);
        assert_eq!(v.key(0x46, true, false, false), KeyOut::Done);
        assert_eq!(v.key(0x1B, false, false, false), KeyOut::Blur);
    }

    #[test]
    fn zoom_scatti_adatta_all_area_e_limiti() {
        let (mut v, _) = viewer(1, 1.0, (0.0, 0.0));
        let z = v.zoom_in();
        assert!((z - 1.25).abs() < 1e-4);
        let z = v.zoom_out();
        assert!((z - 1.0).abs() < 1e-3);
        // Ctrl+0 adatta la pagina 600×800 all'area 600×360 (corpo): contiene l'intera pagina.
        let z = v.zoom_reset();
        let l = v.layout_test().unwrap();
        let p = l.page(0).unwrap();
        assert!(p.w <= 600.0 + 1e-3 && p.h <= 360.0 + 1e-3, "pagina adattata all'area: {p:?} zoom {z}");
        // Limiti 10%–800%.
        for _ in 0..40 {
            v.zoom_in();
        }
        assert!((v.zoom() - MAX_ZOOM).abs() < 1e-4);
        for _ in 0..80 {
            v.zoom_out();
        }
        assert!((v.zoom() - pdf_view::MIN_ZOOM).abs() < 1e-5);
    }

    #[test]
    fn rotella_con_ctrl_zooma_attorno_al_puntatore() {
        let (mut v, r) = viewer(1, 1.0, (0.0, 0.0));
        let body = v.body_test(r);
        let (px, py) = (body.x + 200.0, body.y + 120.0);
        let layout = v.layout_test().unwrap().clone();
        let point = layout.page_point_at(0.0, 0.0, 200.0, 120.0).expect("punto sulla pagina");
        assert!(v.zoom_wheel(px, py, 120));
        assert!((v.zoom() - 1.25).abs() < 1e-4);
        let new_layout = v.layout_test().unwrap();
        let (sx, sy) = v.scroll();
        let page = new_layout.page(0).unwrap();
        let ax = page.x - sx + point.x * new_layout.zoom();
        let ay = page.y - sy + point.y * new_layout.zoom();
        assert!((ax - 200.0).abs() < 1e-2, "punto x sotto il puntatore: {ax}");
        assert!((ay - 120.0).abs() < 1e-2, "punto y sotto il puntatore: {ay}");
        // Fuori dal corpo (intestazione): non consuma.
        assert!(!v.zoom_wheel(body.x + 20.0, r.y + 5.0, 120));
    }

    #[test]
    fn cursore_zoom_nella_barra_di_stato() {
        let (mut v, r) = viewer(2, 1.0, (0.0, 0.0));
        let (_, body, status) = v.areas(r);
        let rail = v.slider_rail_test(r);
        assert!(status.contains(rail.x, rail.y + rail.h / 2.0));
        assert!(!body.contains(rail.x, rail.y + rail.h / 2.0));
        assert!(v.slider_contains(r, rail.x + rail.w / 2.0, status.y + status.h / 2.0));
        let y = status.y + status.h / 2.0;
        let off = v.slider_press(r, rail.x + rail.w * 0.75, y).expect("click sul cursore");
        assert_eq!(off, 0.0);
        assert!(v.slider_focused());
        assert!((v.zoom() - pdf_view::fraction_to_zoom(0.75)).abs() < 1e-3);
        // Trascinamento agli estremi: 10% e 800%.
        v.slider_drag(r, rail.x + rail.w + 50.0, 0.0);
        assert!((v.zoom() - MAX_ZOOM).abs() < 1e-4);
        v.slider_drag(r, rail.x - 50.0, 0.0);
        assert!((v.zoom() - pdf_view::MIN_ZOOM).abs() < 1e-5);
        // Con il cursore col fuoco frecce e Home/Fine cambiano lo zoom.
        v.key(0x27, false, false, false);
        assert!((v.zoom() - pdf_view::MIN_ZOOM * ZOOM_STEP).abs() < 1e-4);
        v.key(0x23, false, false, false);
        assert!((v.zoom() - MAX_ZOOM).abs() < 1e-4);
        v.key(0x24, false, false, false);
        assert!((v.zoom() - pdf_view::MIN_ZOOM).abs() < 1e-5);
        // Perso il fuoco, le frecce tornano a scorrere. Lo zoom mantiene il punto che era al
        // centro (qui una pagina bassa del documento): si riparte dalla cima con Home.
        v.apply_zoom(1.0);
        v.blur();
        v.key(0x24, false, false, false);
        assert_eq!(v.scroll().1, 0.0);
        v.key(0x28, false, false, false);
        assert!((v.scroll().1 - 40.0).abs() < 1e-3);
    }

    #[test]
    fn scrollbar_trascinabili_e_click_sulla_traccia() {
        let (mut v, r) = viewer(4, 1.0, (0.0, 0.0));
        let (_, body, _) = v.areas(r);
        let vx = body.x + body.w - 4.0;
        let max_y = v.layout_test().unwrap().max_scroll_y();
        assert!(max_y > 0.0);
        assert!(v.bar_contains(r, vx, body.y + 100.0));
        // Click sulla traccia in fondo: una pagina avanti.
        assert!(v.bar_press(r, vx, body.y + body.h - 4.0).is_none());
        assert!((v.scroll().1 - body.h * 0.9).abs() < 1e-2);
        // Click sopra il pollice: indietro fino in cima.
        assert!(v.bar_press(r, vx, body.y + 2.0).is_none());
        assert_eq!(v.scroll().1, 0.0);
        // Pollice trascinato oltre i limiti.
        let track = Rect::new(body.x + body.w - BAR, body.y, BAR, body.h);
        let thumb = Bar::new(true, track, body.h, max_y, 0.0).unwrap().thumb();
        let y = thumb.y + 5.0;
        let (vertical, off) = v.bar_press(r, vx, y).expect("pollice");
        assert!(vertical && (off - 5.0).abs() < 1e-3);
        assert_eq!(v.bar_hover_key(r, vx, y), Some(5));
        v.bar_drag(r, true, off, vx, body.y + body.h + 5000.0);
        assert!((v.scroll().1 - max_y).abs() < 1e-3);
        // Trascinamento del corpo esclude le strisce delle barre attive.
        assert!(!v.pan_start(r, vx, body.y + 100.0));
        assert!(v.pan_start(r, body.x + 50.0, body.y + 100.0));
    }

    #[test]
    fn scrollbar_orizzontale_solo_se_la_pagina_eccede() {
        let r = Rect::new(10.0, 20.0, 600.0, 420.0);
        let mut v = PdfViewer::test_empty(Path::new("prova.pdf"));
        v.prepare_test(r, vec![PageSize::new(600.0, 800.0)], 2.0, (0.0, 0.0));
        let (_, body, _) = v.areas(r);
        let hy = body.y + body.h - 4.0;
        let max_x = v.layout_test().unwrap().max_scroll_x();
        assert!(max_x > 0.0);
        assert!(v.bar_contains(r, body.x + 400.0, hy));
        assert!(v.bar_press(r, body.x + 400.0, hy).is_none());
        assert!((v.scroll().0 - body.w * 0.9).abs() < 1e-2);
        // Una pagina che sta tutta nell'area (300×300 nel corpo 600×364): nessuna barra e il
        // corpo resta trascinabile fino al bordo.
        let mut fit = PdfViewer::test_empty(Path::new("piccolo.pdf"));
        fit.prepare_test(r, vec![PageSize::new(300.0, 300.0)], 1.0, (0.0, 0.0));
        assert!(!fit.bar_contains(r, body.x + body.w - 4.0, body.y + 100.0));
        assert!(!fit.bar_contains(r, body.x + 100.0, hy));
        assert!(fit.pan_start(r, body.x + body.w - 4.0, body.y + 100.0));
    }

    #[test]
    fn ripristino_scorrimento_e_pagina() {
        let r = Rect::new(10.0, 20.0, 600.0, 420.0);
        let mut v = PdfViewer::test_empty(Path::new("prova.pdf"));
        v.set_test_document(Document::uniform(4, 600.0, 800.0));
        v.view.set_zoom(1.0);
        v.set_restore(0.0, 836.0, 1);
        v.set_test_area(r);
        assert!((v.scroll().1 - 836.0).abs() < 1e-3);
        assert_eq!(v.page_number(), Some((2, 4)));
        assert_eq!(v.view_state().page, 1);
        // Se lo scorrimento salvato non porta più alla pagina ricordata (es. area diversa) si
        // riporta in cima alla pagina giusta.
        v.set_restore(0.0, 0.0, 2);
        assert_eq!(v.view_state().page, 2);
        assert!((v.scroll().1 - 24.0 - 2.0 * 812.0).abs() < 1e-3);
    }

    #[test]
    fn stati_delle_pagine_e_testo_leggibile() {
        let (mut v, _) = viewer(2, 1.0, (0.0, 0.0));
        v.set_page_state(0, PageState::Ready(raster(32, 32)));
        v.set_page_state(1, PageState::Failed("pagina troppo grande".into()));
        assert!(matches!(v.page_state_of(0), Some(PageState::Ready(_))));
        assert!(matches!(v.page_state_of(1), Some(PageState::Failed(e)) if e == "pagina troppo grande"));
        // Le pagine non visibili si possono togliere dallo stato senza toccare le altre.
        v.set_page_state(1, PageState::Loading);
        assert!(matches!(v.page_state_of(1), Some(PageState::Loading)));
    }
}
