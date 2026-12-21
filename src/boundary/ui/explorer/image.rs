//! Visualizzatore di immagini aperte dall'explorer: il file viene decodificato in background
//! da [`md_assets`] (WIC per PNG/JPEG/GIF/BMP/ICO/WebP, resvg per gli SVG) e disegnato al
//! centro del pannello con uno zoom proprio, reale in percentuale (100% = un pixel
//! dell'immagine per pixel DIP, 10%–800%). Le regole di adattamento, scorrimento, vista visibile
//! e minimappa stanno in [`crate::entity::image_view`].

use super::editor::{Btn, KeyOut, HEADER_H, STATUS_H};
use crate::boundary::platform::gfx::{Draw, hex};
use crate::boundary::system::md_assets::{self, Request, State as Asset};
use crate::boundary::ui::scrollbar::Bar;
use crate::entity::image_view::{Metrics, State};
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

pub struct ImageViewer {
    pub path: PathBuf,
    req: Request,
    /// Dimensioni naturali in pixel, note a caricamento finito.
    natural_px: Option<(u32, u32)>,
    /// Corpo del pannello all'ultimo disegno (per pagina su/giù, rotella e scrollbar).
    body: Rect,
    view: State,
}

impl ImageViewer {
    pub fn open(path: &Path) -> Self {
        let req = Request::Image { src: path.display().to_string(), base: path.parent().map(Path::to_path_buf).unwrap_or_default() };
        Self { path: path.to_path_buf(), req, natural_px: None, body: Rect::new(0.0, 0.0, 0.0, 0.0), view: State::new() }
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
        self.view.zoom_in();
        self.sync_clamp();
        self.view.zoom()
    }

    /// Uno scatto di zoom indietro (`Ctrl+-`).
    pub fn zoom_out(&mut self) -> f32 {
        self.view.zoom_out();
        self.sync_clamp();
        self.view.zoom()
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
        let (w, h) = self.natural_px?;
        if self.body.w <= 0.0 || self.body.h <= 0.0 {
            return None;
        }
        Some(Metrics::new(w as f32, h as f32, self.zoom(), self.body.w, self.body.h))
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

    pub fn draw(&mut self, d: &mut Draw, r: Rect, t: &Theme, focused: bool, hover: Option<(f32, f32)>) {
        let (header, body, status) = self.areas(r);
        self.body = body;
        d.push_clip(r.x, r.y, r.w, r.h);
        d.fill(r.x, r.y, r.w, r.h, hex(t.bg));
        // Intestazione: nome, ✕.
        d.fill(header.x, header.y, header.w, header.h, hex(t.mantle));
        d.fill(header.x, header.y + header.h - 1.0, header.w, 1.0, hex(t.surface));
        if focused {
            d.fill(header.x, header.y + header.h - 2.0, header.w, 2.0, hex(t.accent));
        }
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
                // Scrollbar sottili a tema, coerenti con i limiti della vista.
                let vbar = Bar::new(true, Rect::new(body.x + body.w - BAR, body.y, BAR, body.h), body.h, m.max_scroll_y, sy);
                let hbar = Bar::new(false, Rect::new(body.x, body.y + body.h - BAR, body.w, BAR), body.w, m.max_scroll_x, sx);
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
                d.ui_text(label, center.0 - w2 / 2.0, center.1 - 10.0, w2, 20.0, hex(t.muted));
            }
        }
        d.pop_clip();
        // Barra di stato: dimensioni naturali a sinistra, tipo e zoom reale a destra.
        d.fill(status.x, status.y, status.w, status.h, hex(t.mantle));
        d.fill(status.x, status.y, status.w, 1.0, hex(t.surface));
        if let Some((w, h)) = self.natural_px {
            let dims = format!("{w}×{h} px");
            let w2 = d.r.ui_text_width(&dims);
            d.ui_text(&dims, status.x + 12.0, status.y + 3.0, w2 + 4.0, status.h, hex(t.muted));
        }
        let kind = self.path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_uppercase()).unwrap_or_default();
        let pct = format!("{:.0}", self.zoom() * 100.0);
        let zoom_txt = crate::entity::i18n::fill("zoom {}%", &[&pct]);
        let w2 = d.r.ui_text_width(&zoom_txt);
        d.ui_text(&zoom_txt, status.x + status.w - w2 - 12.0, status.y + 3.0, w2 + 4.0, status.h, hex(t.muted));
        let kw = d.r.ui_text_width(&kind);
        d.ui_text(&kind, status.x + status.w - w2 - 12.0 - kw - 28.0, status.y + 3.0, kw + 4.0, status.h, hex(t.muted));
        d.pop_clip();
    }
}
