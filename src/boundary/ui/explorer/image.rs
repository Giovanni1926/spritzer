//! Visualizzatore di immagini aperte dall'explorer: il file viene decodificato in background
//! da [`md_assets`] (WIC per PNG/JPEG/GIF/BMP/ICO/WebP, resvg per gli SVG) e disegnato al
//! centro del pannello con uno zoom proprio, reale in percentuale (100% = un pixel
//! dell'immagine per pixel DIP, 10%–800%). Le regole di adattamento, scorrimento, vista visibile
//! e minimappa stanno in [`crate::entity::image_view`].
//!
//! Nella barra di stato un cursore regola lo zoom (scala logaritmica fra 10% e 800%, con la
//! percentuale accanto): click sulla traccia, trascinamento del pollice, frecce/Home/Fine col
//! fuoco. `Ctrl+rotella` zooma attorno al puntatore; il trascinamento col tasto sinistro sul
//! corpo sposta la vista.

use super::editor::{Btn, KeyOut, HEADER_H, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::md_assets::{self, Request, State as Asset};
use crate::boundary::ui::scrollbar::{Bar, Hit};
use crate::entity::i18n::tr;
use crate::entity::image_view::{self, Metrics, State, MAX_ZOOM, MIN_ZOOM, ZOOM_STEP};
use crate::entity::layout::Rect;
use crate::entity::theme::Theme;
use std::path::{Path, PathBuf};

/// Estensioni trattate come immagini nell'explorer.
pub fn is_image(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "svgz" | "tif" | "tiff")
    )
}

/// Margine fra l'immagine e i bordi del corpo.
const MARGIN: f32 = 24.0;
/// Spessore della traccia delle scrollbar (come l'editor).
const BAR: f32 = 10.0;
/// Lunghezza della corsa del cursore dello zoom nella barra di stato, raggio del pollice oltre
/// gli estremi, larghezza della casella della percentuale e spazio fra cursore e percentuale.
const SLIDER_W: f32 = 120.0;
const SLIDER_PAD: f32 = 6.0;
const SLIDER_SLOT: f32 = 44.0;
const SLIDER_GAP: f32 = 8.0;

pub struct ImageViewer {
    pub path: PathBuf,
    req: Request,
    /// Dimensioni naturali in pixel, note a caricamento finito.
    natural_px: Option<(u32, u32)>,
    /// Corpo del pannello all'ultimo disegno (per pagina su/giù, rotella e scrollbar).
    body: Rect,
    view: State,
    /// Il cursore dello zoom ha il fuoco della tastiera (frecce, Home/Fine).
    slider_focused: bool,
    /// Tipo mostrato nella barra di stato quando non è un file del disco (diagramma, immagine
    /// remota): `path` allora serve solo per il nome e per riconoscere la scheda.
    loose: Option<&'static str>,
}

impl ImageViewer {
    pub fn open(path: &Path) -> Self {
        let req = Request::File(path.to_path_buf());
        Self {
            path: path.to_path_buf(),
            req,
            natural_px: None,
            body: Rect::new(0.0, 0.0, 0.0, 0.0),
            view: State::new(),
            slider_focused: false,
            loose: None,
        }
    }

    /// Un'immagine o un diagramma già mostrato in un testo Markdown, con lo stesso visore dei
    /// file. `name` è il testo alternativo.
    pub fn of(req: &Request, name: &str) -> Self {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let (title, kind) = match req {
            Request::Image { src, base } => match md_assets::file_of(src, base) {
                Some(path) => return Self::open(&path),
                None => (name.trim(), "Web"),
            },
            Request::File(path) => return Self::open(path),
            Request::Mermaid { .. } => (tr("Diagramma"), "Mermaid"),
        };
        // La stessa immagine riapre la sua scheda: il percorso finto viene dal contenuto.
        let id = BuildHasherDefault::<DefaultHasher>::default().hash_one(req);
        let title: String = title.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { ' ' } else { c }).take(60).collect();
        let title = if title.trim().is_empty() { tr("Immagine").to_string() } else { title.trim().to_string() };
        let path = PathBuf::from(format!("{kind}-{id:016x}")).join(title);
        Self { req: req.clone(), loose: Some(kind), ..Self::open(&path) }
    }

    /// File sul disco, se lo è.
    pub fn file(&self) -> Option<&Path> {
        self.loose.is_none().then_some(self.path.as_path())
    }

    fn asset(&self) -> (Option<std::sync::Arc<crate::entity::geom::Raster>>, Option<String>) {
        match md_assets::get(&self.req) {
            Asset::Ready(r) => (Some(r), None),
            Asset::Failed(e) => (None, Some(e)),
            Asset::Loading => (None, None),
        }
    }

    /// Zoom corrente (1 = 100%).
    pub fn zoom(&self) -> f32 {
        self.view.zoom()
    }

    /// Scorrimento corrente in DIP.
    pub fn scroll(&self) -> (f32, f32) {
        self.view.scroll()
    }

    /// Ripristina lo scorrimento (es. documento riaperto da un workspace).
    pub fn set_scroll(&mut self, x: f32, y: f32) {
        self.view.set_scroll(x, y);
        self.sync_clamp();
    }

    /// Uno scatto di zoom in avanti (`Ctrl+=`), senza toccare editor e anteprima.
    pub fn zoom_in(&mut self) -> f32 {
        self.apply_zoom(self.zoom() * ZOOM_STEP)
    }

    /// Uno scatto di zoom indietro (`Ctrl+-`).
    pub fn zoom_out(&mut self) -> f32 {
        self.apply_zoom(self.zoom() / ZOOM_STEP)
    }

    /// Cambia lo zoom mantenendo fermo il centro dell'area visibile (cursore, frecce, Ctrl+=/-).
    fn apply_zoom(&mut self, zoom: f32) -> f32 {
        match self.natural_px {
            Some((w, h)) if self.body.w > 0.0 && self.body.h > 0.0 => {
                self.view.zoom_to(
                    zoom,
                    self.body.w / 2.0,
                    self.body.h / 2.0,
                    w as f32,
                    h as f32,
                    self.body.w,
                    self.body.h,
                );
            }
            _ => {
                self.view.set_zoom(image_view::clamp_zoom(zoom));
            }
        }
        self.sync_clamp();
        self.view.zoom()
    }

    /// Il cursore dello zoom ha il fuoco della tastiera.
    #[cfg(test)]
    pub fn slider_focused(&self) -> bool {
        self.slider_focused
    }

    /// Toglie il fuoco al cursore dello zoom (click altrove o perdita della tastiera).
    pub fn blur(&mut self) {
        self.slider_focused = false;
    }

    /// Traccia (corsa del pollice) del cursore dello zoom nella barra di stato di `r`.
    fn slider_rail(&self, r: Rect) -> Rect {
        let (_, _, status) = self.areas(r);
        let x = status.x + status.w - 12.0 - SLIDER_SLOT - SLIDER_GAP - SLIDER_W;
        Rect::new(x, status.y + status.h / 2.0 - 2.0, SLIDER_W, 4.0)
    }

    /// Area cliccabile del cursore dello zoom (comprende il raggio del pollice e un po' di
    /// margine in verticale).
    fn slider_hit_rect(&self, r: Rect) -> Rect {
        let rail = self.slider_rail(r);
        Rect::new(rail.x - SLIDER_PAD, rail.y - 8.0, rail.w + 2.0 * SLIDER_PAD, rail.h + 16.0)
    }

    /// Il punto è sul cursore dello zoom?
    pub fn slider_contains(&self, r: Rect, x: f32, y: f32) -> bool {
        self.slider_hit_rect(r).contains(x, y)
    }

    /// Pressione sul cursore dello zoom: dà il fuoco al cursore e restituisce lo scarto del
    /// pollice dal puntatore (per il trascinamento); un click sulla traccia porta subito lo zoom
    /// lì. `None` se il punto non è sul cursore.
    pub fn slider_press(&mut self, r: Rect, x: f32, y: f32) -> Option<f32> {
        if !self.slider_contains(r, x, y) {
            return None;
        }
        self.slider_focused = true;
        let rail = self.slider_rail(r);
        let thumb_x = image_view::slider_thumb_x(self.zoom(), rail.x, rail.w);
        if (x - thumb_x).abs() <= SLIDER_PAD + 1.0 {
            return Some(x - thumb_x);
        }
        let z = image_view::slider_zoom_at(x, rail.x, rail.w);
        self.apply_zoom(z);
        Some(0.0)
    }

    /// Trascinamento del cursore dello zoom: il puntatore, meno lo scarto del pollice, dà lo
    /// zoom sulla traccia (scala logaritmica); la vista resta ferma sul centro.
    pub fn slider_drag(&mut self, r: Rect, x: f32, off: f32) {
        let rail = self.slider_rail(r);
        let z = image_view::slider_zoom_at(x - off, rail.x, rail.w);
        self.apply_zoom(z);
    }

    /// Rettangolo del cursore per il tooltip.
    pub fn slider_tooltip_rect(&self, r: Rect, x: f32, y: f32) -> Option<Rect> {
        let hit = self.slider_hit_rect(r);
        hit.contains(x, y).then_some(hit)
    }

    /// Rettangolo della minimappa in basso a destra del corpo, se l'immagine supera l'area
    /// visibile (altrimenti `None`: niente minimappa). Sta sopra/sinistra le strisce delle
    /// scrollbar attive e ha un margine costante dai bordi del corpo.
    pub fn minimap_rect(&self, r: Rect) -> Option<Rect> {
        let (_, body, _) = self.areas(r);
        let (w, h) = self.natural_px?;
        let m = self.metrics_in(body)?;
        if !m.scrollable() {
            return None;
        }
        image_view::minimap_frame(body, w as f32, h as f32, m.max_scroll_y > 0.0, m.max_scroll_x > 0.0)
    }

    /// Il punto è dentro la minimappa?
    pub fn minimap_contains(&self, r: Rect, x: f32, y: f32) -> bool {
        self.minimap_rect(r).is_some_and(|m| m.contains(x, y))
    }

    /// Pressione sulla minimappa: porta il riquadro della vista sotto il puntatore (centrato e
    /// limitato agli estremi dell'immagine). True se il punto era sulla minimappa.
    pub fn minimap_press(&mut self, r: Rect, x: f32, y: f32) -> bool {
        let Some(map) = self.minimap_rect(r) else { return false };
        if !map.contains(x, y) {
            return false;
        }
        self.minimap_scroll_to(r, map, x, y);
        true
    }

    /// Trascinamento sulla minimappa: la vista segue il puntatore (anche fuori dai bordi della
    /// mappa, con limite agli estremi dell'immagine).
    pub fn minimap_drag(&mut self, r: Rect, x: f32, y: f32) {
        let Some(map) = self.minimap_rect(r) else { return };
        self.minimap_scroll_to(r, map, x, y);
    }

    fn minimap_scroll_to(&mut self, r: Rect, map: Rect, x: f32, y: f32) {
        let (_, body, _) = self.areas(r);
        self.body = body;
        let Some((w, h)) = self.natural_px else { return };
        let Some(m) = self.metrics_in(body) else { return };
        let (sx, sy) = image_view::scroll_for_minimap_at(map, x, y, w as f32, h as f32, self.zoom(), body.w, body.h);
        self.view.set_scroll(sx, sy);
        self.view.clamp(&m);
    }

    /// Pressione sul corpo dell'immagine (fuori da intestazione, scrollbar e minimappa): da qui
    /// parte il trascinamento della vista. `None`/false se il punto non è trascinabile.
    pub fn pan_start(&self, r: Rect, x: f32, y: f32) -> bool {
        let (_, body, _) = self.areas(r);
        if self.natural_px.is_none() || !body.contains(x, y) {
            return false;
        }
        if self.minimap_contains(r, x, y) {
            return false;
        }
        if let Some(m) = self.metrics() {
            // Scrollbar attive: la striscia a destra e quella in fondo restano a loro.
            if m.max_scroll_y > 0.0 && x >= body.x + body.w - BAR {
                return false;
            }
            if m.max_scroll_x > 0.0 && y >= body.y + body.h - BAR {
                return false;
            }
        }
        true
    }

    /// Trascinamento della vista: il contenuto segue il mouse di `(dx, dy)` DIP.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.scroll_delta(-dx, -dy);
    }

    /// Barre di scorrimento del corpo (verticale a destra, orizzontale in fondo), solo se
    /// l'immagine eccede l'area lungo quell'asse.
    fn bars_in(&self, body: Rect) -> (Option<Bar>, Option<Bar>) {
        let Some(m) = self.metrics_in(body) else { return (None, None) };
        let (sx, sy) = self.view.scroll();
        let vbar = Bar::new(true, Rect::new(body.x + body.w - BAR, body.y, BAR, body.h), body.h, m.max_scroll_y, sy);
        let hbar = Bar::new(false, Rect::new(body.x, body.y + body.h - BAR, body.w, BAR), body.w, m.max_scroll_x, sx);
        (vbar, hbar)
    }

    /// Il punto è sulla traccia di una scrollbar attiva?
    pub fn bar_contains(&self, r: Rect, x: f32, y: f32) -> bool {
        let (_, body, _) = self.areas(r);
        let (vbar, hbar) = self.bars_in(body);
        [vbar, hbar].into_iter().flatten().any(|b| b.on_track(x, y))
    }

    /// Pressione su una scrollbar: sul pollice restituisce `(verticale, scarto)` per il
    /// trascinamento; sulla traccia scorre di una pagina nella direzione del click e restituisce
    /// `None`. `None` anche fuori dalle barre.
    pub fn bar_press(&mut self, r: Rect, x: f32, y: f32) -> Option<(bool, f32)> {
        let (_, body, _) = self.areas(r);
        self.body = body;
        let Some(m) = self.metrics_in(body) else { return None };
        let (vbar, hbar) = self.bars_in(body);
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
                    self.view.clamp(&m);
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
        let Some(m) = self.metrics_in(body) else { return };
        let (vbar, hbar) = self.bars_in(body);
        let Some(bar) = (if vertical { vbar } else { hbar }) else { return };
        let s = bar.drag(off, x, y);
        let (sx, sy) = self.view.scroll();
        if vertical {
            self.view.set_scroll(sx, s);
        } else {
            self.view.set_scroll(s, sy);
        }
        self.view.clamp(&m);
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

    /// Rotella con `Ctrl` sul corpo dell'immagine: zooma di uno scatto attorno al puntatore
    /// `(x, y)`. True se il punto è del corpo (consuma l'evento anche se l'immagine non è ancora
    /// caricata). Fuori dal corpo false: la rotella resta allo scorrimento.
    pub fn zoom_wheel(&mut self, x: f32, y: f32, delta: i32) -> bool {
        if !self.body.contains(x, y) {
            return false;
        }
        if delta == 0 {
            return true;
        }
        let Some((w, h)) = self.natural_px else { return true };
        if !(self.body.w > 0.0 && self.body.h > 0.0) {
            return true;
        }
        let factor = ZOOM_STEP.powf(delta as f32 / 120.0);
        self.view.zoom_at(
            factor,
            x - self.body.x,
            y - self.body.y,
            w as f32,
            h as f32,
            self.body.w,
            self.body.h,
        );
        self.sync_clamp();
        true
    }

    /// Riadatta l'immagine all'area (`Ctrl+0`).
    pub fn zoom_reset(&mut self) -> f32 {
        self.view.request_fit();
        self.sync_fit();
        self.sync_clamp();
        self.view.zoom()
    }

    /// Geometria corrente dell'immagine nell'area, se caricata e con l'area nota.
    fn metrics(&self) -> Option<Metrics> {
        self.metrics_in(self.body)
    }

    fn metrics_in(&self, body: Rect) -> Option<Metrics> {
        let (w, h) = self.natural_px?;
        if body.w <= 0.0 || body.h <= 0.0 {
            return None;
        }
        Some(Metrics::new(w as f32, h as f32, self.zoom(), body.w, body.h))
    }

    fn sync_clamp(&mut self) {
        if let Some(m) = self.metrics() {
            self.view.clamp(&m);
        }
    }

    fn sync_fit(&mut self) {
        let Some((w, h)) = self.natural_px else { return };
        if self.body.w > 0.0 && self.body.h > 0.0 {
            self.view.sync_fit(w as f32, h as f32, self.body.w, self.body.h, MARGIN);
        }
    }

    /// Scorrimento di `(dx, dy)` DIP, limitato subito ai limiti della vista.
    fn scroll_delta(&mut self, dx: f32, dy: f32) {
        if let Some(m) = self.metrics() {
            self.view.scroll_by(dx, dy, &m);
        } else {
            let (x, y) = self.view.scroll();
            self.view.set_scroll(x + dx, y + dy);
        }
    }

    /// Pulsante sotto il punto (solo ✕ nell'intestazione).
    pub fn button_at(&self, r: Rect, x: f32, y: f32) -> Option<Btn> {
        self.button_rect_at(r, x, y).map(|(b, _)| b)
    }

    /// Come [`ImageViewer::button_at`], con il rettangolo del pulsante (per il tooltip).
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

    /// Tasto premuto con il visualizzatore attivo.
    pub fn key(&mut self, vk: u16, ctrl: bool, _shift: bool, _alt: bool) -> KeyOut {
        if vk == 0x1B {
            return KeyOut::Blur;
        }
        if ctrl {
            // B , = - 0 restano all'app (prefix, impostazioni, zoom dell'immagine).
            return match vk {
                0x42 | 0xBC | 0xBB | 0xBD | 0x30 => KeyOut::Pass,
                _ => KeyOut::Done,
            };
        }
        // Cursore dello zoom col fuoco: frecce su/giù e destra/sinistra cambiano lo zoom di uno
        // scatto, Home/End vanno agli estremi (10%/800%) invece di scorrere l'immagine.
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
                    self.apply_zoom(MIN_ZOOM);
                    return KeyOut::Done;
                }
                0x23 => {
                    self.apply_zoom(MAX_ZOOM);
                    return KeyOut::Done;
                }
                _ => {}
            }
        }
        let page = (self.body.h * 0.9).max(40.0);
        match vk {
            0x21 => self.scroll_delta(0.0, -page),
            0x22 => self.scroll_delta(0.0, page),
            0x26 => self.scroll_delta(0.0, -40.0),
            0x28 => self.scroll_delta(0.0, 40.0),
            0x25 => self.scroll_delta(-40.0, 0.0),
            0x27 => self.scroll_delta(40.0, 0.0),
            0x24 | 0x23 => {
                if let Some(m) = self.metrics() {
                    let (x, _) = self.view.scroll();
                    if vk == 0x24 {
                        self.view.set_scroll(x, 0.0);
                    } else {
                        self.view.set_scroll(x, m.max_scroll_y);
                    }
                    self.view.clamp(&m);
                }
            }
            _ => return KeyOut::Done,
        }
        KeyOut::Done
    }

    /// Rotella: scorre (Shift per l'orizzontale).
    pub fn wheel(&mut self, delta: i32, horizontal: bool) {
        let d = -(delta as f32) / 120.0 * 60.0;
        if horizontal {
            self.scroll_delta(d, 0.0);
        } else {
            self.scroll_delta(0.0, d);
        }
    }

    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, hover: Option<(f32, f32)>) {
        let (header, body, status) = self.areas(r);
        self.body = body;
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        // Intestazione: nome, ✕.
        d.fill(header.x, header.y, header.w, header.h, hex(t.bg));
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        d.ui_text(&name, header.x + 14.0, header.y + 9.0, header.w * 0.5, 18.0, hex(t.fg));
        let close = self.close_btn(header);
        let hovered = hover.is_some_and(|(x, y)| close.contains(x, y));
        let c = hex(if hovered { t.fg } else { t.muted });
        crate::boundary::ui::widgets::icon_button(d, t, close, crate::entity::style::glyph::CANCEL, crate::entity::style::glyph::Size::Header, crate::entity::style::glyph::Zone::Chrome, hovered, c);

        // Corpo: immagine (o segnaposto/errore) con il proprio zoom reale, centrata se più
        // piccola dell'area, altrimenti spostata dallo scorrimento.
        d.push_clip(body.x, body.y, body.w, body.h);
        d.fill(body.x, body.y, body.w, body.h, hex(t.bg));
        let (img, err) = self.asset();
        let center = (body.x + body.w / 2.0, body.y + body.h / 2.0);
        match (img, err) {
            (Some(img), _) => {
                self.natural_px = Some((img.w, img.h));
                let (nw, nh) = (img.w as f32, img.h as f32);
                self.view.sync_fit(nw, nh, body.w, body.h, MARGIN);
                let m = Metrics::new(nw, nh, self.zoom(), body.w, body.h);
                self.view.clamp(&m);
                let (sx, sy) = self.view.scroll();
                let (ox, oy) = m.origin(body.w, body.h, sx, sy);
                let (x, y) = (body.x + ox, body.y + oy);
                // Sfondo di contrasto sotto le aree trasparenti (PNG).
                d.fill(x, y, m.width, m.height, hex(t.surface));
                d.image(&img, x, y, m.width, m.height, 1.0);
                let (vbar, hbar) = self.bars_in(body);
                // Minimappa in basso a destra, solo quando l'immagine supera l'area visibile.
                if m.scrollable()
                    && let Some(map) = image_view::minimap_frame(body, nw, nh, vbar.is_some(), hbar.is_some())
                {
                    draw_minimap(d, t, &img, map, &m, body, sx, sy, hover);
                }
                // Scrollbar trascinabili a tema, coerenti con i limiti della vista.
                for b in [vbar, hbar].into_iter().flatten() {
                    b.draw(d, t, hover);
                }
            }
            (None, Some(e)) => {
                let w2 = d.r.ui_text_width(&e).min(body.w - 2.0 * MARGIN);
                d.ui_text(&e, center.0 - w2 / 2.0, center.1 - 10.0, w2, 20.0, hex(t.err));
            }
            (None, None) => {
                let label = crate::entity::i18n::tr("Caricamento…");
                let w2 = d.r.ui_text_width(label);
                d.ui_text(label, center.0 - w2 / 2.0, center.1 - 10.0, w2, 20.0, hex(crate::entity::style::secondary(t)));
            }
        }
        d.pop_clip();
        // Barra di stato: dimensioni naturali a sinistra, tipo, cursore dello zoom e percentuale
        // reale a destra.
        d.fill(status.x, status.y, status.w, status.h, hex(t.bg));
        if let Some((w, h)) = self.natural_px {
            let dims = format!("{w}×{h} px");
            let w2 = d.r.ui_text_width(&dims);
            d.ui_text(&dims, status.x + 12.0, status.y + 3.0, w2 + 4.0, status.h, hex(crate::entity::style::secondary(t)));
        }
        let kind = self.loose.map(str::to_string).or_else(|| self.path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_uppercase())).unwrap_or_default();
        let rail = self.slider_rail(r);
        let hit = self.slider_hit_rect(r);
        let hover_slider = hover.is_some_and(|(x, y)| hit.contains(x, y));
        let frac = image_view::zoom_to_fraction(self.zoom());
        crate::boundary::ui::widgets::slider(d, t, rail, frac, hover_slider, self.slider_focused);
        let pct = format!("{:.0}%", self.zoom() * 100.0);
        let pw = d.r.ui_text_width(&pct);
        let pct_x = status.x + status.w - 12.0 - SLIDER_SLOT + (SLIDER_SLOT - pw).max(0.0);
        let pct_col = if self.slider_focused || hover_slider { t.fg } else { t.muted };
        d.ui_text(&pct, pct_x, status.y + 3.0, pw + 4.0, status.h, hex(pct_col));
        let kw = d.r.ui_text_width(&kind);
        d.ui_text(&kind, rail.x - SLIDER_PAD - 16.0 - kw, status.y + 3.0, kw + 4.0, status.h, hex(crate::entity::style::secondary(t)));
        d.pop_clip();
    }
}

/// Disegna la minimappa: anteprima intera dell'immagine, velo sul resto e riquadro della vista.
/// Colori dal tema (sfondo, mantello, accento) leggibili su temi chiari e scuri.
#[allow(clippy::too_many_arguments)]
fn draw_minimap(
    d: &mut Draw,
    t: &Theme,
    img: &std::sync::Arc<crate::entity::geom::Raster>,
    map: Rect,
    m: &Metrics,
    body: Rect,
    sx: f32,
    sy: f32,
    hover: Option<(f32, f32)>,
) {
    let hovered = hover.is_some_and(|(x, y)| map.contains(x, y));
    // Cornice dietro alla mappa per staccarla dall'immagine sottostante, poi l'anteprima.
    d.fill(map.x - 1.5, map.y - 1.5, map.w + 3.0, map.h + 3.0, hex(t.base).with_alpha(0.9));
    d.fill(map.x, map.y, map.w, map.h, hex(t.surface).with_alpha(0.95));
    d.image(img, map.x, map.y, map.w, map.h, 0.95);
    // Velo sul resto della mappa (le quattro fasce attorno al riquadro della vista).
    let vp = m.minimap_viewport(map, body.w, body.h, sx, sy);
    let veil = hex(t.bg).with_alpha(0.55);
    let (mx0, my0, mx1, my1) = (map.x, map.y, map.x + map.w, map.y + map.h);
    let (vx0, vy0, vx1, vy1) = (vp.x, vp.y, vp.x + vp.w, vp.y + vp.h);
    if vy0 > my0 {
        d.fill(mx0, my0, map.w, vy0 - my0, veil);
    }
    if vy1 < my1 {
        d.fill(mx0, vy1, map.w, my1 - vy1, veil);
    }
    if vx0 > mx0 {
        d.fill(mx0, vy0, vx0 - mx0, (vy1 - vy0).max(0.0), veil);
    }
    if vx1 < mx1 {
        d.fill(vx1, vy0, mx1 - vx1, (vy1 - vy0).max(0.0), veil);
    }
    // Riquadro della vista: riempimento leggero d'accento e bordo marcato (più vivo col mouse
    // sopra la mappa).
    if vp.w > 0.0 && vp.h > 0.0 {
        d.fill(vp.x, vp.y, vp.w, vp.h, hex(t.accent).with_alpha(if hovered { 0.20 } else { 0.12 }));
        d.outline(vp.x, vp.y, vp.w, vp.h, hex(t.accent), 1.5);
    }
    d.outline(map.x, map.y, map.w, map.h, hex(if hovered { t.accent } else { t.muted }), 1.0);
}

#[cfg(test)]
impl ImageViewer {
    /// Prepara il visualizzatore per i test dell'explorer: immagine caricata, area del corpo
    /// ricavata da `r`, zoom e scorrimento iniziali.
    pub(super) fn prepare_test(&mut self, r: Rect, w: u32, h: u32, zoom: f32, scroll: (f32, f32)) {
        let (_, body, _) = self.areas(r);
        self.body = body;
        self.natural_px = Some((w, h));
        self.view.set_zoom(zoom);
        self.view.set_scroll(scroll.0, scroll.1);
        self.sync_clamp();
    }

    /// Rettangolo della traccia del cursore dello zoom nella barra di stato di `r`.
    pub(super) fn slider_rail_test(&self, r: Rect) -> Rect {
        self.slider_rail(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagrammi_e_immagini_dei_testi_nel_visore() {
        let mermaid = |code: &str| Request::Mermaid { code: code.into(), dark: true };
        let a = ImageViewer::of(&mermaid("graph TD; A-->B"), "");
        assert!(a.file().is_none(), "un diagramma non è un file");
        assert_eq!(a.path.file_name().unwrap(), "Diagramma");
        assert_eq!(a.path, ImageViewer::of(&mermaid("graph TD; A-->B"), "").path, "lo stesso diagramma riapre la sua scheda");
        assert_ne!(a.path, ImageViewer::of(&mermaid("graph TD; A-->C"), "").path);
        let disk = Request::Image { src: "logo.png".into(), base: PathBuf::from(r"C:\progetto") };
        assert_eq!(ImageViewer::of(&disk, "x").file(), Some(Path::new(r"C:\progetto\logo.png")), "un'immagine del disco è il suo file");
    }

    fn viewer() -> ImageViewer {
        // File inesistente: qui si provano solo geometria e interazioni, senza decodifica.
        let mut v = ImageViewer::open(Path::new("prova.png"));
        v.natural_px = Some((800, 600));
        v.view.set_zoom(1.0);
        v
    }

    fn frame(v: &mut ImageViewer) -> (Rect, Rect, Rect) {
        let r = Rect::new(10.0, 20.0, 600.0, 420.0);
        let (_, body, _) = v.areas(r);
        v.body = body;
        (r, body, v.areas(r).2)
    }

    #[test]
    fn cursore_nella_barra_di_stato_e_percentuale() {
        let mut v = viewer();
        let (r, body, status) = frame(&mut v);
        let rail = v.slider_rail(r);
        // Il cursore sta nella barra di stato, a destra del tipo, non nel corpo né nell'intestazione.
        assert!(status.contains(rail.x, rail.y + rail.h / 2.0));
        assert!(rail.x + rail.w <= status.x + status.w - 12.0);
        assert!(!body.contains(rail.x, rail.y + rail.h / 2.0));
        assert!(v.slider_contains(r, rail.x + rail.w / 2.0, status.y + status.h / 2.0));
        assert!(!v.slider_contains(r, body.x + 20.0, body.y + 20.0));
    }

    #[test]
    fn click_sulla_traccia_e_trascinamento_del_pollice() {
        use crate::entity::image_view::{self, Metrics};
        let mut v = viewer();
        let (r, body, status) = frame(&mut v);
        let rail = v.slider_rail(r);
        let y = status.y + status.h / 2.0;
        // Click sulla traccia a tre quarti della corsa (lontano dal pollice al 100%): lo zoom
        // segue la scala logaritmica e la vista resta ferma sul centro.
        let old = Metrics::new(800.0, 600.0, v.zoom(), body.w, body.h);
        let (ox, oy) = old.origin(body.w, body.h, v.scroll().0, v.scroll().1);
        let fx = (body.w / 2.0 - ox) / old.width;
        let fy = (body.h / 2.0 - oy) / old.height;
        let off = v.slider_press(r, rail.x + rail.w * 0.75, y).expect("click sul cursore");
        assert_eq!(off, 0.0);
        assert!(v.slider_focused());
        assert!((v.zoom() - image_view::fraction_to_zoom(0.75)).abs() < 1e-4);
        let new = Metrics::new(800.0, 600.0, v.zoom(), body.w, body.h);
        let (nx, ny) = new.origin(body.w, body.h, v.scroll().0, v.scroll().1);
        // Il punto che era al centro dell'area resta al centro.
        assert!((nx + fx * new.width - body.w / 2.0).abs() < 1e-2);
        assert!((ny + fy * new.height - body.h / 2.0).abs() < 1e-2);
        // Trascinando il pollice agli estremi la vista va a 800% e 10%, limitata.
        v.slider_drag(r, rail.x + rail.w + 50.0, 0.0);
        assert!((v.zoom() - MAX_ZOOM).abs() < 1e-4);
        v.slider_drag(r, rail.x - 50.0, 0.0);
        assert!((v.zoom() - MIN_ZOOM).abs() < 1e-5);
        // Pressione sul pollice: restituisce lo scarto per non farlo saltare.
        let rail = v.slider_rail(r);
        let thumb = image_view::slider_thumb_x(v.zoom(), rail.x, rail.w);
        let off = v.slider_press(r, thumb + 2.0, y).expect("pressione sul pollice");
        assert!((off - 2.0).abs() < 1e-3);
        assert!((v.zoom() - MIN_ZOOM).abs() < 1e-5);
        // Fuori dal cursore: niente pressione.
        assert!(v.slider_press(r, body.x + 10.0, body.y + 10.0).is_none());
    }

    #[test]
    fn tastiera_sul_cursore_zoom() {
        use crate::entity::image_view::{MAX_ZOOM, MIN_ZOOM, ZOOM_STEP};
        let mut v = viewer();
        let (r, _body, status) = frame(&mut v);
        let rail = v.slider_rail(r);
        let y = status.y + status.h / 2.0;
        assert!(v.slider_press(r, rail.x + rail.w * 0.5, y).is_some());
        let base = v.zoom();
        // Destra/su: uno scatto in avanti; sinistra/giù: indietro.
        v.key(0x27, false, false, false);
        assert!((v.zoom() - (base * ZOOM_STEP).min(MAX_ZOOM)).abs() < 1e-4);
        v.key(0x28, false, false, false);
        assert!((v.zoom() - base).abs() < 1e-3);
        v.key(0x26, false, false, false);
        assert!((v.zoom() - (base * ZOOM_STEP).min(MAX_ZOOM)).abs() < 1e-4);
        v.key(0x25, false, false, false);
        assert!((v.zoom() - base).abs() < 1e-3);
        v.key(0x25, false, false, false);
        assert!((v.zoom() - base / ZOOM_STEP).abs() < 1e-3);
        // Home/End vanno agli estremi della scala.
        v.key(0x24, false, false, false);
        assert!((v.zoom() - MIN_ZOOM).abs() < 1e-5);
        v.key(0x23, false, false, false);
        assert!((v.zoom() - MAX_ZOOM).abs() < 1e-4);
        // Perso il fuoco, le frecce tornano a scorrerei.
        v.blur();
        assert!(!v.slider_focused());
        let sx = v.scroll().0;
        v.key(0x27, false, false, false);
        assert!((v.scroll().0 - (sx + 40.0)).abs() < 1e-3);
    }

    #[test]
    fn rotella_con_ctrl_zooma_attorno_al_puntatore() {
        use crate::entity::image_view::Metrics;
        let mut v = viewer();
        let (r, body, _) = frame(&mut v);
        // Punto del corpo a (200, 120) dal suo angolo in alto a sinistra.
        let (px, py) = (body.x + 200.0, body.y + 120.0);
        let old = Metrics::new(800.0, 600.0, v.zoom(), body.w, body.h);
        let (ox, oy) = old.origin(body.w, body.h, v.scroll().0, v.scroll().1);
        let fx = (200.0 - ox) / old.width;
        let fy = (120.0 - oy) / old.height;
        let before = v.scroll();
        // Rotella su di uno scatto: 125%, il punto sotto il puntatore resta fermo.
        assert!(v.zoom_wheel(px, py, 120));
        assert!((v.zoom() - 1.25).abs() < 1e-5);
        let new = Metrics::new(800.0, 600.0, v.zoom(), body.w, body.h);
        let (nx, ny) = new.origin(body.w, body.h, v.scroll().0, v.scroll().1);
        assert!((nx + fx * new.width - 200.0).abs() < 1e-2);
        assert!((ny + fy * new.height - 120.0).abs() < 1e-2);
        // Rotella indietro: torna a 100% e allo scorrimento di prima.
        assert!(v.zoom_wheel(px, py, -120));
        assert!((v.zoom() - 1.0).abs() < 1e-5);
        assert!((v.scroll().0 - before.0).abs() < 1e-2 && (v.scroll().1 - before.1).abs() < 1e-2);
        // Fuori dal corpo (intestazione): non consuma e non cambia lo zoom.
        let z = v.zoom();
        assert!(!v.zoom_wheel(body.x + 20.0, r.y + 5.0, 120));
        assert_eq!(v.zoom(), z);
    }

    #[test]
    fn trascinamento_del_corpo_esclude_intestazione_e_scrollbar() {
        let mut v = viewer();
        let (r, body, _) = frame(&mut v);
        // A 100% in area 600×... l'immagine 800×600 è più grande: scrollbar attive.
        assert!(v.metrics().is_some());
        assert!(v.pan_start(r, body.x + 50.0, body.y + 50.0));
        // Intestazione e barra di stato fuori.
        assert!(!v.pan_start(r, r.x + 50.0, r.y + 8.0));
        assert!(!v.pan_start(r, r.x + 50.0, r.y + r.h - 8.0));
        // Strisce delle scrollbar a destra e in fondo.
        assert!(!v.pan_start(r, body.x + body.w - 4.0, body.y + 50.0));
        assert!(!v.pan_start(r, body.x + 50.0, body.y + body.h - 4.0));
        // Trascinando verso destra il contenuto segue il mouse: lo scorrimento cala.
        v.view.set_scroll(150.0, 120.0);
        v.pan(20.0, -10.0);
        assert!((v.scroll().0 - 130.0).abs() < 1e-3);
        assert!((v.scroll().1 - 130.0).abs() < 1e-3);
        // Oltre i limiti: fermo a zero / al massimo.
        v.pan(10000.0, 10000.0);
        assert_eq!(v.scroll(), (0.0, 0.0));
    }

    #[test]
    fn scrollbar_trascinabili_e_click_sulla_traccia() {
        let mut v = ImageViewer::open(Path::new("prova.png"));
        v.natural_px = Some((800, 3000));
        v.view.set_zoom(1.0);
        v.view.set_scroll(0.0, 0.0);
        let r = Rect::new(10.0, 20.0, 600.0, 420.0);
        let (_, body, _) = v.areas(r);
        v.body = body;
        v.sync_clamp();
        let vx = body.x + body.w - 4.0;
        let m = v.metrics().unwrap();
        assert_eq!(m.max_scroll_y, 3000.0 - body.h);
        assert!(v.bar_contains(r, vx, body.y + 100.0));
        assert!(v.bar_contains(r, body.x + 100.0, body.y + body.h - 4.0));
        // Click sulla traccia sotto il pollice: una pagina avanti (0.9 dell'area visibile).
        assert!(v.bar_press(r, vx, body.y + body.h - 4.0).is_none());
        assert!((v.scroll().1 - body.h * 0.9).abs() < 1e-3);
        // Click sulla traccia sopra il pollice: una pagina indietro, ferma a zero.
        assert!(v.bar_press(r, vx, body.y + 1.0).is_none());
        assert_eq!(v.scroll().1, 0.0);
        // Pressione sul pollice: scarto dal suo inizio. Trascinando oltre i limiti (anche fuori
        // dall'area) lo scorrimento si ferma a zero / al massimo.
        let track = Rect::new(body.x + body.w - BAR, body.y, BAR, body.h);
        let thumb = Bar::new(true, track, body.h, m.max_scroll_y, 0.0).unwrap().thumb();
        let y = thumb.y + 5.0;
        let (vertical, off) = v.bar_press(r, vx, y).expect("pollice verticale");
        assert!(vertical && (off - 5.0).abs() < 1e-3);
        assert_eq!(v.bar_hover_key(r, vx, y), Some(5));
        v.bar_drag(r, true, off, vx, body.y - 500.0);
        assert_eq!(v.scroll().1, 0.0);
        v.bar_drag(r, true, off, vx, body.y + body.h + 5000.0);
        assert_eq!(v.scroll().1, m.max_scroll_y);
        // Il trascinamento del corpo non parte sopra le barre.
        assert!(!v.pan_start(r, vx, body.y + 100.0));
        assert!(v.pan_start(r, body.x + 50.0, body.y + 100.0));
    }

    #[test]
    fn scrollbar_orizzontale_e_niente_barre_se_l_immagine_sta_tutta() {
        let r = Rect::new(10.0, 20.0, 600.0, 420.0);
        let mut v = ImageViewer::open(Path::new("prova.png"));
        v.natural_px = Some((3000, 600));
        v.view.set_zoom(1.0);
        v.view.set_scroll(0.0, 0.0);
        let (_, body, _) = v.areas(r);
        v.body = body;
        v.sync_clamp();
        let hy = body.y + body.h - 4.0;
        let m = v.metrics().unwrap();
        assert_eq!(m.max_scroll_x, 3000.0 - body.w);
        // Click sulla traccia a destra del pollice: una pagina avanti.
        assert!(v.bar_contains(r, body.x + 400.0, hy));
        assert!(v.bar_press(r, body.x + 400.0, hy).is_none());
        assert!((v.scroll().0 - body.w * 0.9).abs() < 1e-3);
        // Click a sinistra del pollice: una pagina indietro fino a zero.
        assert!(v.bar_press(r, body.x + 5.0, hy).is_none());
        assert_eq!(v.scroll().0, 0.0);
        // Hover vicino al pollice orizzontale.
        let track = Rect::new(body.x, body.y + body.h - BAR, body.w, BAR);
        let thumb = Bar::new(false, track, body.w, m.max_scroll_x, 0.0).unwrap().thumb();
        assert_eq!(v.bar_hover_key(r, thumb.x + 5.0, hy), Some(6));
        assert_eq!(v.bar_hover_key(r, body.x + body.w - 200.0, hy), None);
        // Immagine che sta tutta nell'area: nessuna barra, nessuna pressione né hover, e la
        // striscia resta trascinabile come corpo.
        let mut fit = ImageViewer::open(Path::new("prova.png"));
        fit.natural_px = Some((800, 600));
        fit.view.set_zoom(0.5);
        fit.view.set_scroll(0.0, 0.0);
        let (_, body2, _) = fit.areas(r);
        fit.body = body2;
        fit.sync_clamp();
        assert!(!fit.bar_contains(r, body2.x + body2.w - 4.0, body2.y + 100.0));
        assert!(!fit.bar_contains(r, body2.x + 100.0, body2.y + body2.h - 4.0));
        assert!(fit.bar_press(r, body2.x + body2.w - 4.0, body2.y + 100.0).is_none());
        assert_eq!(fit.bar_hover_key(r, body2.x + body2.w - 4.0, body2.y + 100.0), None);
        assert!(fit.pan_start(r, body2.x + body2.w - 4.0, body2.y + 100.0));
    }

    #[test]
    fn minimappa_compare_solo_se_servire_e_sta_in_basso_a_destra() {
        let mut v = viewer();
        let (r, body, _) = frame(&mut v);
        // 800×600 a 100% supera l'area del corpo: minimappa in basso a destra, dentro il corpo,
        // con margine costante e senza coprire le strisce delle scrollbar.
        let m = v.metrics().unwrap();
        let map = v.minimap_rect(r).expect("minimappa con immagine che eccede");
        assert!(map.w <= 160.0 + 1e-3 && map.h <= 120.0 + 1e-3);
        assert!((map.w / map.h - 800.0 / 600.0).abs() < 1e-3);
        assert!(map.x >= body.x && map.y >= body.y);
        assert!(map.x + map.w <= body.x + body.w - image_view::MINIMAP_MARGIN + 1e-3);
        assert!(map.y + map.h <= body.y + body.h - image_view::MINIMAP_MARGIN + 1e-3);
        if m.max_scroll_x > 0.0 {
            assert!(map.y + map.h <= body.y + body.h - BAR - image_view::MINIMAP_MARGIN + 1e-3);
        }
        if m.max_scroll_y > 0.0 {
            assert!(map.x + map.w <= body.x + body.w - BAR - image_view::MINIMAP_MARGIN + 1e-3);
        }
        assert!(v.minimap_contains(r, map.cx(), map.cy()));
        // Il trascinamento del corpo non parte sulla minimappa (che ha precedenza).
        assert!(!v.pan_start(r, map.cx(), map.cy()));
        assert!(v.pan_start(r, map.x - 5.0, map.cy()));
        // Immagine che sta tutta nell'area: nessuna minimappa e il corpo si trascina.
        v.view.set_zoom(0.4);
        v.view.set_scroll(0.0, 0.0);
        v.sync_clamp();
        assert!(v.minimap_rect(r).is_none());
        assert!(!v.minimap_contains(r, map.cx(), map.cy()));
        assert!(!v.minimap_press(r, map.cx(), map.cy()));
        assert!(v.pan_start(r, map.cx(), map.cy()));
        // Solo una direzione eccede (verticale): la mappa si scosta solo della striscia verticale.
        let mut tall = ImageViewer::open(Path::new("prova.png"));
        tall.natural_px = Some((500, 3000));
        tall.view.set_zoom(1.0);
        let (r2, body2, _) = frame(&mut tall);
        let map2 = tall.minimap_rect(r2).expect("minimappa verticale");
        assert!((map2.x + map2.w - (body2.x + body2.w - BAR - image_view::MINIMAP_MARGIN)).abs() < 1e-3);
        assert!((map2.y + map2.h - (body2.y + body2.h - image_view::MINIMAP_MARGIN)).abs() < 1e-3);
    }

    #[test]
    fn click_e_trascinamento_sulla_minimappa_spostano_la_vista() {
        let mut v = viewer();
        let (r, body, _) = frame(&mut v);
        let map = v.minimap_rect(r).unwrap();
        let m = v.metrics().unwrap();
        assert!(m.max_scroll_x > 0.0 && m.max_scroll_y > 0.0);
        // Click al centro della minimappa: il riquadro della vista si centra lì (scorrimento
        // a metà dei massimi, con clamp).
        assert!(v.minimap_press(r, map.cx(), map.cy()));
        let (sx, sy) = v.scroll();
        assert!((sx - m.max_scroll_x / 2.0).abs() < 1e-2, "scroll x {sx} su {}", m.max_scroll_x);
        assert!((sy - m.max_scroll_y / 2.0).abs() < 1e-2, "scroll y {sy} su {}", m.max_scroll_y);
        // Trascinando prima in alto a sinistra e poi oltre il fondo a destra: limitato agli estremi.
        v.minimap_drag(r, map.x, map.y);
        assert_eq!(v.scroll(), (0.0, 0.0));
        v.minimap_drag(r, map.x + map.w + 500.0, map.y + map.h + 500.0);
        assert!((v.scroll().0 - m.max_scroll_x).abs() < 1e-3);
        assert!((v.scroll().1 - m.max_scroll_y).abs() < 1e-3);
        // Trascinamento dentro la mappa: il centro del riquadro segue il puntatore.
        v.minimap_drag(r, map.x + map.w * 0.25, map.y + map.h * 0.5);
        let expected = m.scroll_for_fraction(0.25, 0.5, body.w, body.h);
        assert!((v.scroll().0 - expected.0).abs() < 1e-2);
        assert!((v.scroll().1 - expected.1).abs() < 1e-2);
        // Fuori dalla minimappa nessuna pressione.
        assert!(!v.minimap_press(r, map.x - 20.0, map.y - 20.0));
    }
}
