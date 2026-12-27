//! Regole pure della vista PDF a pagine continue: disposizione verticale di pagine anche di
//! formato diverso (margine attorno alla pila e spazio fra una pagina e l'altra), adattamento
//! alla larghezza o all'area, zoom reale in percentuale (100% = un pixel della pagina per pixel
//! DIP, 10%–800%), limiti di scorrimento, pagina visibile e più vicina al centro, scorrimento
//! per portare una pagina in vista, punto della pagina sotto il puntatore con zoom attorno al
//! cursore e riquadro visibile per disegnare solo le pagine necessarie.
//!
//! Non conosce piattaforma, finestra né rendering: riceve solo le dimensioni DIP delle pagine e
//! dell'area visibile. Riusa le regole comuni di zoom di [`crate::entity::image_view`].

use crate::entity::geom::Rect;
pub use crate::entity::image_view::{
    clamp_scroll, clamp_zoom, fraction_to_zoom, slider_thumb_x, slider_zoom_at, zoom_to_fraction,
    MAX_ZOOM, MIN_ZOOM, ZOOM_STEP,
};

/// Margine predefinito attorno alla pila di pagine e spazio predefinito fra due pagine (DIP).
pub const DEFAULT_MARGIN: f32 = 24.0;
pub const DEFAULT_GAP: f32 = 12.0;

fn positive_or_zero(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

fn non_negative(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

/// Dimensione naturale di una pagina in DIP (a 100% = un pixel della pagina per pixel DIP).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageSize {
    pub w: f32,
    pub h: f32,
}

impl PageSize {
    pub fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }

    /// True se la dimensione è positiva e finita: una pagina non valida è trattata come vuota
    /// (0×0) senza mandare in confusione il layout delle altre.
    pub fn is_valid(&self) -> bool {
        self.w.is_finite() && self.h.is_finite() && self.w > 0.0 && self.h > 0.0
    }
}

/// Sorgente delle pagine di un documento: solo le loro dimensioni naturali in DIP, nell'ordine
/// del documento (anche formati misti). Nessun contenuto né I/O.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pages: Vec<PageSize>,
}

impl Document {
    pub fn new(pages: Vec<PageSize>) -> Self {
        Self { pages }
    }

    /// Documento di `count` pagine tutte uguali di `w`×`h` DIP.
    pub fn uniform(count: usize, w: f32, h: f32) -> Self {
        Self { pages: vec![PageSize::new(w, h); count] }
    }

    pub fn pages(&self) -> &[PageSize] {
        &self.pages
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn page_size(&self, index: usize) -> Option<PageSize> {
        self.pages.get(index).copied()
    }

    /// Larghezza massima fra le pagine valide (0 se non ce ne sono).
    pub fn max_width(&self) -> f32 {
        self.pages.iter().filter(|p| p.is_valid()).map(|p| p.w).fold(0.0_f32, f32::max)
    }

    /// Altezza massima fra le pagine valide (0 se non ce ne sono).
    pub fn max_height(&self) -> f32 {
        self.pages.iter().filter(|p| p.is_valid()).map(|p| p.h).fold(0.0_f32, f32::max)
    }
}

/// Margine attorno alla pila di pagine e spazio fra pagine consecutive, in DIP. I valori non
/// finiti o negativi valgono zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutConfig {
    pub margin: f32,
    pub gap: f32,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self { margin: DEFAULT_MARGIN, gap: DEFAULT_GAP }
    }
}

impl LayoutConfig {
    pub fn new(margin: f32, gap: f32) -> Self {
        Self { margin, gap }
    }

    fn clean(self) -> (f32, f32) {
        (non_negative(self.margin), non_negative(self.gap))
    }
}

/// Zoom per «adatta alla larghezza»: la pagina più larga del documento riempie l'area visibile
/// meno il margine ai lati. Può superare il 100% per pagine piccole e resta nei limiti
/// 10%–800%. Documento vuoto, area non valida o pagine senza dimensione valida → 100%.
pub fn fit_width_zoom(doc: &Document, area_w: f32, margin: f32) -> f32 {
    if !(area_w.is_finite() && area_w > 0.0) {
        return 1.0;
    }
    let max_w = doc.max_width();
    if !(max_w > 0.0) {
        return 1.0;
    }
    let m = non_negative(margin);
    let mut avail = area_w - 2.0 * m;
    // Area più stretta del doppio margine: il margine si annulla invece di lasciare zero spazio.
    if !(avail > 0.0) {
        avail = area_w;
    }
    clamp_zoom(avail / max_w)
}

/// Zoom per «adatta all'area»: la pagina più alta e quella più larga stanno entrambe nell'area
/// visibile meno il margine; nessuna pagina valida viene tagliata. Limiti 10%–800%.
/// Documento vuoto o area non valida → 100%.
pub fn fit_area_zoom(doc: &Document, area_w: f32, area_h: f32, margin: f32) -> f32 {
    if !(area_w.is_finite() && area_w > 0.0 && area_h.is_finite() && area_h > 0.0) {
        return 1.0;
    }
    let max_w = doc.max_width();
    let max_h = doc.max_height();
    if !(max_w > 0.0 && max_h > 0.0) {
        return 1.0;
    }
    let m = non_negative(margin);
    let mut avail_w = area_w - 2.0 * m;
    let mut avail_h = area_h - 2.0 * m;
    if !(avail_w > 0.0) {
        avail_w = area_w;
    }
    if !(avail_h > 0.0) {
        avail_h = area_h;
    }
    clamp_zoom((avail_w / max_w).min(avail_h / max_h))
}

/// Modalità di zoom della vista: le due modalità di adattamento (ricalcolano lo zoom a ogni
/// [`View::sync`]) oppure zoom percentuale reale scelto dall'utente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomMode {
    FitWidth,
    FitArea,
    Manual,
}

/// Punto di una pagina in coordinate naturali DIP (0..larghezza, 0..altezza della pagina).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PagePoint {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

/// Disposizione verticale delle pagine per un dato zoom e area visibile. I rettangoli delle
/// pagine sono in coordinate del contenuto (origine in alto a sinistra del contenuto, prima
/// dello scorrimento): la pagina `i` a schermo si ottiene togliendo `(scroll_x, scroll_y)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    zoom: f32,
    view_w: f32,
    view_h: f32,
    margin: f32,
    gap: f32,
    content_w: f32,
    content_h: f32,
    pages: Vec<Rect>,
}

impl Layout {
    /// Calcola la disposizione di `doc` a `zoom` (limitato a 10%–800%) in un'area
    /// `view_w`×`view_h` (valori non validi → 0). Le pagine sono impilate dall'alto verso il
    /// basso partendo dal margine; larghezze diverse sono centrate sulla pagina più larga, e
    /// quando l'intera pila sta nell'area le pagine sono centrate nell'area.
    pub fn new(doc: &Document, zoom: f32, view_w: f32, view_h: f32, cfg: LayoutConfig) -> Self {
        let zoom = clamp_zoom(zoom);
        let vw = positive_or_zero(view_w);
        let vh = positive_or_zero(view_h);
        let (margin, gap) = cfg.clean();

        let stack_w = positive_or_zero(doc.max_width() * zoom);
        let content_w = (stack_w + 2.0 * margin).max(vw);
        let fits_width = stack_w + 2.0 * margin <= vw;

        let mut pages = Vec::with_capacity(doc.len());
        let mut y = margin;
        let mut sum_h = 0.0_f32;
        for size in doc.pages() {
            let (w, h) = if size.is_valid() {
                (positive_or_zero(size.w * zoom), positive_or_zero(size.h * zoom))
            } else {
                (0.0, 0.0)
            };
            let x = if fits_width { (vw - w) / 2.0 } else { margin + (stack_w - w) / 2.0 };
            pages.push(Rect::new(x, y, w, h));
            sum_h += h;
            y += h + gap;
        }
        let content_h = if pages.is_empty() { 0.0 } else { 2.0 * margin + sum_h + gap * (pages.len() - 1) as f32 };

        Self {
            zoom,
            view_w: vw,
            view_h: vh,
            margin,
            gap,
            content_w,
            content_h,
            pages,
        }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Dimensioni dell'area visibile (sanitizzate).
    pub fn view_size(&self) -> (f32, f32) {
        (self.view_w, self.view_h)
    }

    pub fn margin(&self) -> f32 {
        self.margin
    }

    pub fn gap(&self) -> f32 {
        self.gap
    }

    /// Dimensioni del contenuto (pila di pagine con margini), almeno pari alla larghezza
    /// dell'area; l'altezza è quella della pila e può essere minore dell'area.
    pub fn content_size(&self) -> (f32, f32) {
        (self.content_w, self.content_h)
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn pages(&self) -> &[Rect] {
        &self.pages
    }

    /// Rettangolo della pagina `index` nel contenuto (dimensione a schermo inclusa: `w`/`h`
    /// sono i DIP della pagina a questo zoom; 0×0 per una pagina di dimensione non valida).
    pub fn page(&self, index: usize) -> Option<Rect> {
        self.pages.get(index).copied()
    }

    /// Scorrimento massimo orizzontale e verticale (0 se il contenuto sta nell'area).
    pub fn max_scroll_x(&self) -> f32 {
        (self.content_w - self.view_w).max(0.0)
    }

    pub fn max_scroll_y(&self) -> f32 {
        (self.content_h - self.view_h).max(0.0)
    }

    /// Rettangolo della pagina `index` in coordinate dell'area visibile (relative all'angolo in
    /// alto a sinistra dell'area), con lo scorrimento limitato ai massimi.
    pub fn page_screen(&self, index: usize, scroll_x: f32, scroll_y: f32) -> Option<Rect> {
        let r = self.page(index)?;
        let sx = clamp_scroll(scroll_x, self.max_scroll_x());
        let sy = clamp_scroll(scroll_y, self.max_scroll_y());
        Some(Rect::new(r.x - sx, r.y - sy, r.w, r.h))
    }

    /// Riquadro visibile in coordinate del contenuto: l'area visibile spostata dallo scorrimento
    /// (limitato) e ritagliata al contenuto. Se non c'è contenuto ha altezza zero.
    pub fn visible_rect(&self, scroll_x: f32, scroll_y: f32) -> Rect {
        let sx = clamp_scroll(scroll_x, self.max_scroll_x());
        let sy = clamp_scroll(scroll_y, self.max_scroll_y());
        let w = self.view_w.min((self.content_w - sx).max(0.0));
        let h = self.view_h.min((self.content_h - sy).max(0.0));
        Rect::new(sx, sy, w, h)
    }

    /// Indici delle pagine valide che si sovrappongono a `rect` (in coordinate del contenuto),
    /// con sovrapposizione strettamente positiva in entrambe le direzioni.
    pub fn pages_in_rect(&self, rect: Rect) -> Vec<usize> {
        if !(rect.w.is_finite() && rect.h.is_finite() && rect.w > 0.0 && rect.h > 0.0)
            || !(rect.x.is_finite() && rect.y.is_finite())
        {
            return Vec::new();
        }
        let right = rect.x + rect.w;
        let bottom = rect.y + rect.h;
        self.pages
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.w > 0.0
                    && r.h > 0.0
                    && r.x < right
                    && r.x + r.w > rect.x
                    && r.y < bottom
                    && r.y + r.h > rect.y
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Pagine da disegnare per lo scorrimento dato (indici in ordine di documento).
    pub fn visible_pages(&self, scroll_x: f32, scroll_y: f32) -> Vec<usize> {
        self.pages_in_rect(self.visible_rect(scroll_x, scroll_y))
    }

    /// Pagine visibili con il loro rettangolo in coordinate dell'area (pronte da disegnare).
    pub fn visible_page_screen(&self, scroll_x: f32, scroll_y: f32) -> Vec<(usize, Rect)> {
        let sx = clamp_scroll(scroll_x, self.max_scroll_x());
        let sy = clamp_scroll(scroll_y, self.max_scroll_y());
        self.visible_pages(scroll_x, scroll_y)
            .into_iter()
            .filter_map(|i| self.page(i).map(|r| (i, Rect::new(r.x - sx, r.y - sy, r.w, r.h))))
            .collect()
    }

    /// Pagina visibile per lo scorrimento verticale dato: quella che copre più area
    /// dell'area visibile (a parità di copertura la prima dall'alto). Se nessuna pagina copre
    /// l'area (area di altezza zero) ricade sulla pagina più vicina al centro.
    pub fn visible_page(&self, scroll_y: f32) -> Option<usize> {
        let sy = clamp_scroll(scroll_y, self.max_scroll_y());
        let top = sy;
        let bottom = sy + self.view_h;
        let mut best: Option<(usize, f32)> = None;
        for (i, r) in self.pages.iter().enumerate() {
            if r.h <= 0.0 {
                continue;
            }
            let overlap = (r.y + r.h).min(bottom) - r.y.max(top);
            if overlap > 0.0 && best.map_or(true, |(_, b)| overlap > b) {
                best = Some((i, overlap));
            }
        }
        match best {
            Some((i, _)) => Some(i),
            None => self.nearest_to_center(scroll_y),
        }
    }

    /// Pagina più vicina al centro dell'area visibile (distanza dal rettangolo della pagina al
    /// centro; a parità la prima dall'alto).
    pub fn nearest_to_center(&self, scroll_y: f32) -> Option<usize> {
        let sy = clamp_scroll(scroll_y, self.max_scroll_y());
        let center = sy + self.view_h / 2.0;
        let mut best: Option<(usize, f32)> = None;
        for (i, r) in self.pages.iter().enumerate() {
            if r.h <= 0.0 {
                continue;
            }
            let d = if center < r.y {
                r.y - center
            } else if center > r.y + r.h {
                center - (r.y + r.h)
            } else {
                0.0
            };
            if best.map_or(true, |(_, b)| d < b) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Scorrimento verticale che porta la pagina `index` in vista, allineandone l'alto al bordo
    /// superiore dell'area (limitato ai massimi). Indice inesistente → 0.
    pub fn scroll_to_page(&self, index: usize) -> f32 {
        match self.pages.get(index) {
            Some(r) => clamp_scroll(r.y, self.max_scroll_y()),
            None => 0.0,
        }
    }

    /// Scorrimento verticale per `PagGiù`: porta in vista la pagina successiva a quella
    /// attualmente visibile (o l'ultima se già in fondo).
    pub fn scroll_to_next_page(&self, scroll_y: f32) -> f32 {
        if self.pages.is_empty() {
            return 0.0;
        }
        let cur = self.visible_page(scroll_y).unwrap_or(0);
        let next = (cur + 1).min(self.pages.len() - 1);
        self.scroll_to_page(next)
    }

    /// Scorrimento verticale per `PagSu`: porta in vista la pagina precedente a quella
    /// attualmente visibile (o la prima se già in cima).
    pub fn scroll_to_prev_page(&self, scroll_y: f32) -> f32 {
        if self.pages.is_empty() {
            return 0.0;
        }
        let cur = self.visible_page(scroll_y).unwrap_or(0);
        let prev = cur.saturating_sub(1);
        self.scroll_to_page(prev)
    }

    /// Scorrimento verticale per `Fine`: fondo del documento.
    pub fn scroll_to_end(&self) -> f32 {
        self.max_scroll_y()
    }

    /// Punto della pagina sotto il puntatore `(px, py)` relativo all'area visibile, con lo
    /// scorrimento dato (limitato). `None` se il puntatore è nel margine, nello spazio fra le
    /// pagine, fuori area o non finito.
    pub fn page_point_at(&self, scroll_x: f32, scroll_y: f32, px: f32, py: f32) -> Option<PagePoint> {
        if !(px.is_finite() && py.is_finite()) || !(self.zoom > 0.0) {
            return None;
        }
        let sx = clamp_scroll(scroll_x, self.max_scroll_x()) + px;
        let sy = clamp_scroll(scroll_y, self.max_scroll_y()) + py;
        for (i, r) in self.pages.iter().enumerate() {
            if r.w > 0.0 && r.h > 0.0 && sx >= r.x && sx < r.x + r.w && sy >= r.y && sy < r.y + r.h {
                return Some(PagePoint {
                    page: i,
                    x: (sx - r.x) / self.zoom,
                    y: (sy - r.y) / self.zoom,
                });
            }
        }
        None
    }

    /// Scorrimento che tiene il punto `point` della pagina sotto il puntatore `(px, py)`
    /// dell'area, con il layout corrente (usato dopo un cambio di zoom).
    pub fn scroll_for_page_point(&self, point: PagePoint, px: f32, py: f32) -> (f32, f32) {
        let Some(r) = self.pages.get(point.page) else {
            return (0.0, 0.0);
        };
        let px = if px.is_finite() { px } else { self.view_w / 2.0 };
        let py = if py.is_finite() { py } else { self.view_h / 2.0 };
        let sx = clamp_scroll(r.x + point.x * self.zoom - px, self.max_scroll_x());
        let sy = clamp_scroll(r.y + point.y * self.zoom - py, self.max_scroll_y());
        (sx, sy)
    }
}

/// Stato del visualizzatore PDF: zoom reale in percentuale (10%–800%), modalità di adattamento
/// (alla larghezza all'apertura, all'area o manuale) e scorrimento.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    zoom: f32,
    mode: ZoomMode,
    scroll_x: f32,
    scroll_y: f32,
}

impl Default for View {
    fn default() -> Self {
        Self::new()
    }
}

impl View {
    pub fn new() -> Self {
        Self { zoom: 1.0, mode: ZoomMode::FitWidth, scroll_x: 0.0, scroll_y: 0.0 }
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn mode(&self) -> ZoomMode {
        self.mode
    }

    pub fn scroll(&self) -> (f32, f32) {
        (self.scroll_x, self.scroll_y)
    }

    pub fn is_fit(&self) -> bool {
        self.mode != ZoomMode::Manual
    }

    /// Layout corrente con lo zoom dello stato (senza ricalcolare l'adattamento).
    pub fn layout(&self, doc: &Document, area_w: f32, area_h: f32, cfg: LayoutConfig) -> Layout {
        Layout::new(doc, self.zoom, area_w, area_h, cfg)
    }

    /// Se lo stato è in adattamento ricalcola lo zoom dalla documentazione e dall'area, limita
    /// lo scorrimento ai massimi del layout e restituisce il layout risultante.
    pub fn sync(&mut self, doc: &Document, area_w: f32, area_h: f32, cfg: LayoutConfig) -> Layout {
        match self.mode {
            ZoomMode::FitWidth => self.zoom = fit_width_zoom(doc, area_w, cfg.margin),
            ZoomMode::FitArea => self.zoom = fit_area_zoom(doc, area_w, area_h, cfg.margin),
            ZoomMode::Manual => self.zoom = clamp_zoom(self.zoom),
        }
        let layout = Layout::new(doc, self.zoom, area_w, area_h, cfg);
        self.scroll_x = clamp_scroll(self.scroll_x, layout.max_scroll_x());
        self.scroll_y = clamp_scroll(self.scroll_y, layout.max_scroll_y());
        layout
    }

    /// Imposta lo scorrimento grezzo; va limitato con [`View::clamp`] o al disegno.
    pub fn set_scroll(&mut self, x: f32, y: f32) {
        self.scroll_x = x;
        self.scroll_y = y;
    }

    /// Limita lo scorrimento ai massimi del layout.
    pub fn clamp(&mut self, layout: &Layout) {
        self.scroll_x = clamp_scroll(self.scroll_x, layout.max_scroll_x());
        self.scroll_y = clamp_scroll(self.scroll_y, layout.max_scroll_y());
    }

    /// Aggiunge uno scorrimento, limitato subito ai massimi del layout.
    pub fn scroll_by(&mut self, dx: f32, dy: f32, layout: &Layout) {
        let (dx, dy) = if dx.is_finite() && dy.is_finite() { (dx, dy) } else { (0.0, 0.0) };
        let sx = if self.scroll_x.is_finite() { self.scroll_x } else { 0.0 };
        let sy = if self.scroll_y.is_finite() { self.scroll_y } else { 0.0 };
        self.scroll_x = clamp_scroll(sx + dx, layout.max_scroll_x());
        self.scroll_y = clamp_scroll(sy + dy, layout.max_scroll_y());
    }

    /// Cambia modalità di zoom (lo zoom effettivo si aggiorna al successivo [`View::sync`]).
    pub fn set_mode(&mut self, mode: ZoomMode) {
        self.mode = mode;
    }

    pub fn fit_width(&mut self) {
        self.mode = ZoomMode::FitWidth;
    }

    pub fn fit_area(&mut self) {
        self.mode = ZoomMode::FitArea;
    }

    /// Fissa uno zoom esplicito (limitato a 10%–800%) ed esce dall'adattamento.
    pub fn set_zoom(&mut self, zoom: f32) -> f32 {
        self.zoom = clamp_zoom(zoom);
        self.mode = ZoomMode::Manual;
        self.zoom
    }

    /// Uno scatto di zoom in avanti (`Ctrl+=`, 25%).
    pub fn zoom_in(&mut self) -> f32 {
        self.set_zoom(self.zoom * ZOOM_STEP)
    }

    /// Uno scatto di zoom indietro (`Ctrl+-`, 25%).
    pub fn zoom_out(&mut self) -> f32 {
        self.set_zoom(self.zoom / ZOOM_STEP)
    }

    /// Cambia lo zoom di `factor` mantenendo fermo il punto della pagina sotto il puntatore
    /// `(px, py)` dell'area (per `Ctrl+rotella` e gesti di zoom). Se il puntatore non è su una
    /// pagina (margine, spazio fra pagine) cambia lo zoom e limita lo scorrimento. Puntatore non
    /// finito → si usa il centro dell'area. Fattore non valido o ≤ 0 → lo zoom non cambia.
    #[allow(clippy::too_many_arguments)]
    pub fn zoom_at(
        &mut self,
        factor: f32,
        px: f32,
        py: f32,
        doc: &Document,
        area_w: f32,
        area_h: f32,
        cfg: LayoutConfig,
    ) -> f32 {
        if !factor.is_finite() || factor <= 0.0 {
            return self.zoom;
        }
        let vw = positive_or_zero(area_w);
        let vh = positive_or_zero(area_h);
        let px = if px.is_finite() { px } else { vw / 2.0 };
        let py = if py.is_finite() { py } else { vh / 2.0 };
        let old = Layout::new(doc, self.zoom, vw, vh, cfg);
        let anchor = old.page_point_at(self.scroll_x, self.scroll_y, px, py);
        let zoom = self.set_zoom(self.zoom * factor);
        let new = Layout::new(doc, zoom, vw, vh, cfg);
        match anchor {
            Some(point) => {
                let (sx, sy) = new.scroll_for_page_point(point, px, py);
                self.scroll_x = sx;
                self.scroll_y = sy;
            }
            None => {
                self.scroll_x = clamp_scroll(self.scroll_x, new.max_scroll_x());
                self.scroll_y = clamp_scroll(self.scroll_y, new.max_scroll_y());
            }
        }
        zoom
    }

    /// Porta lo zoom esattamente a `zoom` (limitato a 10%–800%) mantenendo fermo il punto sotto
    /// il puntatore `(px, py)` dell'area. Se il valore non cambia lascia anche la modalità com'è.
    #[allow(clippy::too_many_arguments)]
    pub fn zoom_to(
        &mut self,
        zoom: f32,
        px: f32,
        py: f32,
        doc: &Document,
        area_w: f32,
        area_h: f32,
        cfg: LayoutConfig,
    ) -> f32 {
        let target = clamp_zoom(zoom);
        if !(self.zoom > 0.0 && self.zoom.is_finite())
            || !(area_w.is_finite() && area_w > 0.0 && area_h.is_finite() && area_h > 0.0)
        {
            return self.set_zoom(target);
        }
        if (target - self.zoom).abs() < 1e-6 {
            return self.zoom;
        }
        self.zoom_at(target / self.zoom, px, py, doc, area_w, area_h, cfg)
    }

    /// Porta in vista la pagina `index` (`scroll_to_page` del layout).
    pub fn scroll_to_page(&mut self, layout: &Layout, index: usize) {
        self.scroll_y = layout.scroll_to_page(index);
    }

    /// `PagGiù`: pagina successiva.
    pub fn page_down(&mut self, layout: &Layout) {
        self.scroll_y = layout.scroll_to_next_page(self.scroll_y);
    }

    /// `PagSu`: pagina precedente.
    pub fn page_up(&mut self, layout: &Layout) {
        self.scroll_y = layout.scroll_to_prev_page(self.scroll_y);
    }

    /// `Home`: in cima al documento (mantiene lo scorrimento orizzontale).
    pub fn home(&mut self) {
        self.scroll_y = 0.0;
    }

    /// `Fine`: in fondo al documento (mantiene lo scorrimento orizzontale).
    pub fn end(&mut self, layout: &Layout) {
        self.scroll_y = layout.scroll_to_end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn assert_rect(r: Rect, x: f32, y: f32, w: f32, h: f32) {
        assert!(
            close(r.x, x) && close(r.y, y) && close(r.w, w) && close(r.h, h),
            "rettangolo {r:?}, atteso ({x}, {y}, {w}, {h})"
        );
    }

    const CFG: LayoutConfig = LayoutConfig { margin: 24.0, gap: 12.0 };

    #[test]
    fn pagina_size_e_documento() {
        assert!(PageSize::new(100.0, 200.0).is_valid());
        assert!(!PageSize::new(0.0, 200.0).is_valid());
        assert!(!PageSize::new(-1.0, 200.0).is_valid());
        assert!(!PageSize::new(f32::NAN, 200.0).is_valid());
        assert!(!PageSize::new(100.0, f32::INFINITY).is_valid());

        let doc = Document::uniform(3, 800.0, 1000.0);
        assert_eq!(doc.len(), 3);
        assert!(!doc.is_empty());
        assert_eq!(doc.max_width(), 800.0);
        assert_eq!(doc.max_height(), 1000.0);
        assert_eq!(doc.page_size(1), Some(PageSize::new(800.0, 1000.0)));
        assert_eq!(doc.page_size(3), None);

        let mixed = Document::new(vec![
            PageSize::new(800.0, 1000.0),
            PageSize::new(f32::NAN, 500.0),
            PageSize::new(1200.0, 600.0),
            PageSize::new(0.0, 0.0),
        ]);
        assert_eq!(mixed.max_width(), 1200.0);
        assert_eq!(mixed.max_height(), 1000.0);

        let empty = Document::default();
        assert!(empty.is_empty());
        assert_eq!(empty.max_width(), 0.0);
        assert_eq!(empty.max_height(), 0.0);
    }

    #[test]
    fn layout_di_una_pagina_centrata() {
        let doc = Document::uniform(1, 800.0, 1000.0);
        let l = Layout::new(&doc, 1.0, 1000.0, 800.0, CFG);
        assert_eq!(l.page_count(), 1);
        // 800 sta in 1000: centrata orizzontalmente; in verticale parte dal margine in alto.
        assert_rect(l.page(0).unwrap(), 100.0, 24.0, 800.0, 1000.0);
        assert_eq!(l.content_size(), (1000.0, 1048.0));
        assert_eq!(l.max_scroll_x(), 0.0);
        assert_eq!(l.max_scroll_y(), 248.0);
        // Pagina più larga dell'area: margine a sinistra e scorrimento orizzontale.
        let wide = Layout::new(&doc, 2.0, 1000.0, 800.0, CFG);
        assert_rect(wide.page(0).unwrap(), 24.0, 24.0, 1600.0, 2000.0);
        assert_eq!(wide.content_size(), (1648.0, 2048.0));
        assert_eq!(wide.max_scroll_x(), 648.0);
        assert_eq!(wide.max_scroll_y(), 1248.0);
    }

    #[test]
    fn layout_di_molte_pagine_uguali() {
        let doc = Document::uniform(5, 800.0, 1000.0);
        let cfg = LayoutConfig::new(10.0, 5.0);
        let l = Layout::new(&doc, 0.5, 1000.0, 600.0, cfg);
        assert_eq!(l.page_count(), 5);
        for i in 0..5 {
            let y = 10.0 + i as f32 * 505.0;
            assert_rect(l.page(i).unwrap(), 300.0, y, 400.0, 500.0);
        }
        // 20 di margini + 5×500 di pagine + 4×5 di spazi.
        assert_eq!(l.content_size(), (1000.0, 2540.0));
        assert_eq!(l.max_scroll_x(), 0.0);
        assert_eq!(l.max_scroll_y(), 1940.0);
    }

    #[test]
    fn layout_a_formati_misti() {
        let doc = Document::new(vec![
            PageSize::new(800.0, 1000.0),
            PageSize::new(400.0, 600.0),
            PageSize::new(1200.0, 800.0),
        ]);
        let cfg = LayoutConfig::new(20.0, 10.0);
        let l = Layout::new(&doc, 1.0, 900.0, 700.0, cfg);
        // La pagina più larga (1200) supera l'area: pila larga 1240 con margine 20, scroll 340.
        assert_eq!(l.content_size(), (1240.0, 2460.0));
        assert_eq!(l.max_scroll_x(), 340.0);
        assert_eq!(l.max_scroll_y(), 1760.0);
        // Larghezze diverse sono centrate sulla pagina più larga.
        assert_rect(l.page(0).unwrap(), 220.0, 20.0, 800.0, 1000.0);
        assert_rect(l.page(1).unwrap(), 420.0, 1030.0, 400.0, 600.0);
        assert_rect(l.page(2).unwrap(), 20.0, 1640.0, 1200.0, 800.0);
        // A schermo si toglie lo scorrimento.
        assert_rect(l.page_screen(1, 100.0, 500.0).unwrap(), 320.0, 530.0, 400.0, 600.0);
        assert_eq!(l.page_screen(3, 0.0, 0.0), None);
        // Anche con la pila tutta nell'area, i formati restano centrati sull'area.
        let small = Layout::new(&doc, 0.5, 1000.0, 600.0, cfg);
        assert_eq!(small.max_scroll_x(), 0.0);
        assert_rect(small.page(0).unwrap(), 300.0, 20.0, 400.0, 500.0);
        assert_rect(small.page(1).unwrap(), 400.0, 530.0, 200.0, 300.0);
        assert_rect(small.page(2).unwrap(), 200.0, 840.0, 600.0, 400.0);
    }

    #[test]
    fn zoom_adattato_alla_larghezza_e_all_area() {
        let doc = Document::new(vec![
            PageSize::new(800.0, 1000.0),
            PageSize::new(1200.0, 600.0),
        ]);
        // Adatta alla larghezza: 1200 riempie 1000-2×20 = 960 → 0.8.
        assert!(close(fit_width_zoom(&doc, 1000.0, 20.0), 0.8));
        // Adatta all'area: larghezza 0.8, altezza 660/1000 = 0.66 → vince 0.66.
        assert!(close(fit_area_zoom(&doc, 1000.0, 700.0, 20.0), 0.66));
        // Una pagina piccola si ingrandisce per adattarla (fino all'800%).
        let small = Document::uniform(1, 50.0, 50.0);
        assert!(close(fit_width_zoom(&small, 1000.0, 20.0), 8.0));
        assert!(close(fit_area_zoom(&small, 1000.0, 1000.0, 20.0), 8.0));
        // Una pagina enorme si ferma al 10%.
        let huge = Document::uniform(1, 100000.0, 100000.0);
        assert_eq!(fit_width_zoom(&huge, 1000.0, 20.0), MIN_ZOOM);
        assert_eq!(fit_area_zoom(&huge, 1000.0, 1000.0, 20.0), MIN_ZOOM);
        // Area più stretta del doppio margine: il margine si annulla.
        let medium = Document::uniform(1, 300.0, 100.0);
        assert!(close(fit_width_zoom(&medium, 40.0, 24.0), 40.0 / 300.0));
        // Documento vuoto, pagine non valide o area non valida → 100%.
        let empty = Document::default();
        assert_eq!(fit_width_zoom(&empty, 1000.0, 20.0), 1.0);
        assert_eq!(fit_area_zoom(&empty, 1000.0, 1000.0, 20.0), 1.0);
        let bad = Document::new(vec![PageSize::new(f32::NAN, 100.0)]);
        assert_eq!(fit_width_zoom(&bad, 1000.0, 20.0), 1.0);
        assert_eq!(fit_area_zoom(&bad, 1000.0, 1000.0, 20.0), 1.0);
        assert_eq!(fit_width_zoom(&doc, 0.0, 20.0), 1.0);
        assert_eq!(fit_width_zoom(&doc, f32::NAN, 20.0), 1.0);
        assert_eq!(fit_area_zoom(&doc, 1000.0, 0.0, 20.0), 1.0);
        assert_eq!(fit_area_zoom(&doc, 1000.0, f32::INFINITY, 20.0), 1.0);
        // Margine non finito → zero.
        assert!(close(fit_width_zoom(&doc, 1000.0, f32::NAN), 1000.0 / 1200.0));
    }

    #[test]
    fn zoom_reale_e_limiti_estremi() {
        let doc = Document::uniform(1, 100.0, 100.0);
        let max = Layout::new(&doc, 100.0, 50.0, 50.0, CFG);
        assert_eq!(max.zoom(), MAX_ZOOM);
        assert_rect(max.page(0).unwrap(), 24.0, 24.0, 800.0, 800.0);
        let min = Layout::new(&doc, 0.001, 50.0, 50.0, CFG);
        assert_eq!(min.zoom(), MIN_ZOOM);
        assert!(close(min.page(0).unwrap().w, 10.0));
        // 200% = il doppio esatto dei DIP della pagina.
        let double = Layout::new(&doc, 2.0, 400.0, 400.0, CFG);
        assert_rect(double.page(0).unwrap(), 100.0, 24.0, 200.0, 200.0);
        // Zoom non finito → 100%.
        let nan = Layout::new(&doc, f32::NAN, 400.0, 400.0, CFG);
        assert_eq!(nan.zoom(), 1.0);
        assert_rect(nan.page(0).unwrap(), 150.0, 24.0, 100.0, 100.0);
    }

    #[test]
    fn scorrimento_massimo_e_limiti() {
        let doc = Document::uniform(3, 1000.0, 1000.0);
        let cfg = LayoutConfig::new(0.0, 0.0);
        let l = Layout::new(&doc, 1.0, 400.0, 300.0, cfg);
        assert_eq!(l.max_scroll_x(), 600.0);
        // 3×1000 = 3000, area 300 → 2700.
        assert_eq!(l.max_scroll_y(), 2700.0);

        let mut v = View::new();
        v.set_zoom(1.0);
        v.scroll_by(5000.0, 5000.0, &l);
        assert_eq!(v.scroll(), (600.0, 2700.0));
        v.scroll_by(-10000.0, -10000.0, &l);
        assert_eq!(v.scroll(), (0.0, 0.0));
        v.scroll_by(f32::NAN, 100.0, &l);
        assert_eq!(v.scroll(), (0.0, 0.0));
        v.set_scroll(f32::NAN, f32::INFINITY);
        v.clamp(&l);
        // NaN resta a 0, +inf va al massimo.
        assert_eq!(v.scroll(), (0.0, 2700.0));
        v.set_scroll(-50.0, -50.0);
        v.clamp(&l);
        assert_eq!(v.scroll(), (0.0, 0.0));
        // Contenuto che sta nell'area: non ci si sposta.
        let fits = Layout::new(&Document::uniform(1, 100.0, 50.0), 1.0, 400.0, 300.0, cfg);
        assert_eq!((fits.max_scroll_x(), fits.max_scroll_y()), (0.0, 0.0));
        v.scroll_by(100.0, 100.0, &fits);
        assert_eq!(v.scroll(), (0.0, 0.0));
    }

    #[test]
    fn pagina_visibile_e_piu_vicina_al_centro() {
        // Tre pagine 500×500 senza margine né spazio, area alta 600.
        let doc = Document::uniform(3, 500.0, 500.0);
        let cfg = LayoutConfig::new(0.0, 0.0);
        let l = Layout::new(&doc, 1.0, 500.0, 600.0, cfg);
        // In cima: pagina 0 visibile per intero, pagina 1 per 100.
        assert_eq!(l.visible_page(0.0), Some(0));
        assert_eq!(l.nearest_to_center(0.0), Some(0));
        // A metà: pagina 1 occupa 500 su 600 (pagina 0: 50, pagina 2: 50).
        assert_eq!(l.visible_page(450.0), Some(1));
        assert_eq!(l.nearest_to_center(450.0), Some(1));
        // Al fondo (900): pagina 2 visibile.
        assert_eq!(l.visible_page(9999.0), Some(2));
        assert_eq!(l.nearest_to_center(9999.0), Some(2));
        // Scorrimento oltre i limiti viene limitato come il modello.
        assert_eq!(l.visible_page(-100.0), Some(0));
        // Pagina 0 e pagina 2 lontane, viewport in mezzo alla pagina 1.
        assert_eq!(l.visible_page(500.0), Some(1));
        assert_eq!(l.nearest_to_center(500.0), Some(1));

        // Area alta 300 con due pagine 100×100 e spazio 100: il centro (150) cade nel buco,
        // equidistante; vince la prima dall'alto.
        let spaced = Document::uniform(2, 100.0, 100.0);
        let sp = Layout::new(&spaced, 1.0, 100.0, 300.0, LayoutConfig::new(0.0, 100.0));
        assert_rect(sp.page(0).unwrap(), 0.0, 0.0, 100.0, 100.0);
        assert_rect(sp.page(1).unwrap(), 0.0, 200.0, 100.0, 100.0);
        assert_eq!(sp.nearest_to_center(0.0), Some(0));

        // Documento vuoto o pagine non valide: nessuna pagina.
        assert_eq!(Layout::new(&Document::default(), 1.0, 100.0, 100.0, cfg).visible_page(0.0), None);
        assert_eq!(Layout::new(&Document::default(), 1.0, 100.0, 100.0, cfg).nearest_to_center(0.0), None);
        let invalid = Document::new(vec![PageSize::new(f32::NAN, 100.0), PageSize::new(100.0, 100.0)]);
        let il = Layout::new(&invalid, 1.0, 100.0, 100.0, cfg);
        assert_eq!(il.visible_page(0.0), Some(1));
        assert_eq!(il.nearest_to_center(0.0), Some(1));

        // Pagina più alta dell'area: resta la pagina visibile finché la si scorre.
        let tall = Document::uniform(2, 100.0, 1000.0);
        let tl = Layout::new(&tall, 1.0, 100.0, 200.0, cfg);
        assert_eq!(tl.visible_page(0.0), Some(0));
        assert_eq!(tl.visible_page(900.0), Some(0));
        assert_eq!(tl.visible_page(950.0), Some(1));
        assert_eq!(tl.nearest_to_center(900.0), Some(0));
        assert_eq!(tl.nearest_to_center(950.0), Some(1));
    }

    #[test]
    fn scorrimento_per_pag_su_pag_giu_home_fine() {
        let doc = Document::uniform(4, 500.0, 500.0);
        let cfg = LayoutConfig::new(0.0, 0.0);
        let l = Layout::new(&doc, 1.0, 500.0, 400.0, cfg);
        // 4×500 = 2000, area 400 → massimo 1600.
        assert_eq!(l.scroll_to_page(0), 0.0);
        assert_eq!(l.scroll_to_page(1), 500.0);
        assert_eq!(l.scroll_to_page(3), 1500.0);
        assert_eq!(l.scroll_to_page(9), 0.0);
        assert_eq!(l.scroll_to_next_page(0.0), 500.0);
        assert_eq!(l.scroll_to_next_page(500.0), 1000.0);
        assert_eq!(l.scroll_to_next_page(1000.0), 1500.0);
        // Già all'ultima pagina: resta lì.
        assert_eq!(l.scroll_to_next_page(1500.0), 1500.0);
        assert_eq!(l.scroll_to_prev_page(1500.0), 1000.0);
        assert_eq!(l.scroll_to_prev_page(500.0), 0.0);
        // Già alla prima pagina: resta in cima.
        assert_eq!(l.scroll_to_prev_page(0.0), 0.0);
        // Pagina molto più alta dell'area: PagGiù passa alla successiva.
        let tall = Document::uniform(2, 100.0, 1000.0);
        let tl = Layout::new(&tall, 1.0, 100.0, 300.0, cfg);
        assert_eq!(tl.scroll_to_next_page(0.0), 1000.0);
        assert_eq!(tl.scroll_to_prev_page(1000.0), 0.0);

        let mut v = View::new();
        v.set_zoom(1.0);
        v.set_scroll(0.0, 0.0);
        v.page_down(&l);
        assert_eq!(v.scroll().1, 500.0);
        v.page_down(&l);
        assert_eq!(v.scroll().1, 1000.0);
        v.page_up(&l);
        assert_eq!(v.scroll().1, 500.0);
        v.home();
        assert_eq!(v.scroll().1, 0.0);
        v.end(&l);
        assert_eq!(v.scroll().1, 1600.0);
        v.scroll_to_page(&l, 2);
        assert_eq!(v.scroll().1, 1000.0);

        // Documento vuoto: tutto a zero.
        let empty = Layout::new(&Document::default(), 1.0, 500.0, 400.0, cfg);
        assert_eq!(empty.scroll_to_next_page(10.0), 0.0);
        assert_eq!(empty.scroll_to_prev_page(10.0), 0.0);
        assert_eq!(empty.scroll_to_end(), 0.0);
    }

    #[test]
    fn riquadro_visibile_e_pagine_da_disegnare() {
        let doc = Document::uniform(5, 800.0, 1000.0);
        let cfg = LayoutConfig::new(10.0, 10.0);
        let l = Layout::new(&doc, 1.0, 820.0, 600.0, cfg);
        // Pagine: y = 10, 1020, 2030, 3040, 4050; contenuto largo 820 (tutta l'area).
        assert_rect(l.visible_rect(0.0, 0.0), 0.0, 0.0, 820.0, 600.0);
        assert_eq!(l.visible_pages(0.0, 0.0), vec![0]);
        let vis = l.visible_page_screen(0.0, 0.0);
        assert_eq!(vis.len(), 1);
        assert_rect(vis[0].1, 10.0, 10.0, 800.0, 1000.0);
        // Scorrimento a cavallo fra pagina 1 e 2 (1020..2020): visibile 1020..1620.
        let pages = l.visible_pages(0.0, 1020.0);
        assert_eq!(pages, vec![1]);
        // A cavallo del bordo fra pagina 0 e 1 (y 990..1590): entrambe.
        assert_eq!(l.visible_pages(0.0, 990.0), vec![0, 1]);
        let vis = l.visible_page_screen(0.0, 990.0);
        assert_eq!(vis.len(), 2);
        assert_rect(vis[0].1, 10.0, 10.0 - 990.0, 800.0, 1000.0);
        assert_rect(vis[1].1, 10.0, 1020.0 - 990.0, 800.0, 1000.0);
        // Al fondo: l'ultima pagina e il margine inferiore ritagliato.
        let sy = l.max_scroll_y();
        assert_eq!(l.visible_pages(0.0, sy), vec![4]);
        let vr = l.visible_rect(0.0, sy);
        assert!(close(vr.y, sy));
        assert!(close(vr.h, l.view_size().1));
        // Oltre i limiti lo scorrimento usato è quello limitato.
        assert_eq!(l.visible_pages(0.0, 99999.0), vec![4]);
        // Scorrimento orizzontale: pagina 1 con formati misti esce dall'area.
        let mixed = Document::new(vec![PageSize::new(1000.0, 500.0), PageSize::new(100.0, 500.0)]);
        let ml = Layout::new(&mixed, 1.0, 1000.0, 400.0, LayoutConfig::new(0.0, 0.0));
        // Pagina stretta centrata in 1000: x = 450..550; la larga x = 0..1000.
        assert_rect(ml.page(0).unwrap(), 0.0, 0.0, 1000.0, 500.0);
        assert_rect(ml.page(1).unwrap(), 450.0, 500.0, 100.0, 500.0);
        assert_eq!(ml.max_scroll_x(), 0.0);
        // Con una pagina più larga della vista (2000) e una stretta (100).
        let huge = Document::new(vec![PageSize::new(2000.0, 500.0), PageSize::new(100.0, 500.0)]);
        let hl = Layout::new(&huge, 1.0, 1000.0, 500.0, LayoutConfig::new(0.0, 0.0));
        // Pila 2000: stretta centrata x = 950..1050.
        assert_rect(hl.page(1).unwrap(), 950.0, 500.0, 100.0, 500.0);
        assert_eq!(hl.max_scroll_x(), 1000.0);
        // La stretta è centrata sulla pila e tocca l'area a qualunque scorrimento orizzontale.
        assert_eq!(hl.visible_pages(0.0, 500.0), vec![1]);
        assert_eq!(hl.visible_pages(1000.0, 500.0), vec![1]);
        // pages_in_rect: confine a contatto (sovrapposizione nulla) escluso, interna inclusa.
        assert_eq!(hl.pages_in_rect(Rect::new(1050.0, 500.0, 100.0, 100.0)), Vec::<usize>::new());
        assert!(hl.pages_in_rect(Rect::new(1049.0, 500.0, 100.0, 100.0)).contains(&1));
        // Rettangolo non valido: nessuna pagina.
        assert_eq!(hl.pages_in_rect(Rect::new(0.0, 0.0, 0.0, 50.0)), Vec::<usize>::new());
        assert_eq!(hl.pages_in_rect(Rect::new(f32::NAN, 0.0, 50.0, 50.0)), Vec::<usize>::new());
    }

    #[test]
    fn area_nulla_o_non_valida() {
        let doc = Document::uniform(2, 800.0, 1000.0);
        let zero = Layout::new(&doc, 1.0, 0.0, 0.0, CFG);
        assert_eq!(zero.view_size(), (0.0, 0.0));
        assert_eq!(zero.visible_pages(0.0, 0.0), Vec::<usize>::new());
        assert!(zero.visible_page_screen(0.0, 0.0).is_empty());
        assert_eq!(zero.visible_rect(0.0, 0.0).w, 0.0);
        assert_eq!(zero.visible_rect(0.0, 0.0).h, 0.0);
        assert_eq!(zero.page_point_at(0.0, 0.0, 0.0, 0.0), None);
        // Ancora una pagina "vicina al centro" (che è in cima) e uno scorrimento limitato.
        assert_eq!(zero.visible_page(0.0), Some(0));
        assert_eq!(zero.nearest_to_center(0.0), Some(0));
        assert!(zero.max_scroll_x().is_finite() && zero.max_scroll_y().is_finite());

        let bad = Layout::new(&doc, 1.0, f32::NAN, f32::INFINITY, CFG);
        assert_eq!(bad.view_size(), (0.0, 0.0));
        assert_eq!(bad.visible_pages(0.0, 0.0), Vec::<usize>::new());
        assert_eq!(bad.page_point_at(0.0, 0.0, 0.0, 0.0), None);

        // View con area nulla: sync non va in panico e lo zoom adattato torna 100%.
        let mut v = View::new();
        let l = v.sync(&doc, 0.0, 0.0, CFG);
        assert_eq!(v.zoom(), 1.0);
        assert_eq!(l.view_size(), (0.0, 0.0));
        assert_eq!(v.scroll(), (0.0, 0.0));
    }

    #[test]
    fn pagine_e_configurazione_non_finite() {
        let doc = Document::new(vec![
            PageSize::new(f32::NAN, 100.0),
            PageSize::new(100.0, 100.0),
            PageSize::new(f32::INFINITY, 0.0),
            PageSize::new(-50.0, 100.0),
        ]);
        let cfg = LayoutConfig::new(f32::NAN, -10.0);
        let l = Layout::new(&doc, 1.0, 200.0, 200.0, cfg);
        assert_eq!(l.margin(), 0.0);
        assert_eq!(l.gap(), 0.0);
        // Pagine non valide: rettangolo 0×0, non disegnabili né selezionabili.
        assert_rect(l.page(0).unwrap(), 100.0, 0.0, 0.0, 0.0);
        assert_rect(l.page(1).unwrap(), 50.0, 0.0, 100.0, 100.0);
        // Le pagine non valide dopo quella valida stanno sotto di essa (y = 100), con altezza 0.
        assert_rect(l.page(2).unwrap(), 100.0, 100.0, 0.0, 0.0);
        assert_rect(l.page(3).unwrap(), 100.0, 100.0, 0.0, 0.0);
        assert_eq!(l.visible_pages(0.0, 0.0), vec![1]);
        assert_eq!(l.visible_page(0.0), Some(1));
        assert_eq!(l.nearest_to_center(0.0), Some(1));
        assert_eq!(l.page_point_at(0.0, 0.0, 60.0, 20.0), Some(PagePoint { page: 1, x: 10.0, y: 20.0 }));
        // Una pagina valida ma gigantesca a 800% non produce valori non finiti.
        let huge = Document::uniform(1, f32::MAX, f32::MAX);
        let hl = Layout::new(&huge, MAX_ZOOM, 100.0, 100.0, CFG);
        assert!(hl.page(0).unwrap().w.is_finite() && hl.page(0).unwrap().h.is_finite());
        assert!(hl.max_scroll_x().is_finite() && hl.max_scroll_y().is_finite());
        assert!(hl.content_size().0.is_finite() && hl.content_size().1.is_finite());
    }

    #[test]
    fn margini_e_spazi_ai_bordi() {
        let doc = Document::uniform(2, 80.0, 100.0);
        // Senza margine né spazio: le pagine si toccano e partono da zero.
        let tight = Layout::new(&doc, 1.0, 100.0, 100.0, LayoutConfig::new(0.0, 0.0));
        assert_rect(tight.page(0).unwrap(), 10.0, 0.0, 80.0, 100.0);
        assert_rect(tight.page(1).unwrap(), 10.0, 100.0, 80.0, 100.0);
        assert_eq!(tight.content_size(), (100.0, 200.0));
        // Area stretta rispetto al doppio margine: la pagina esce a destra con il suo margine.
        let narrow = Layout::new(&doc, 1.0, 100.0, 300.0, LayoutConfig::new(20.0, 10.0));
        assert_rect(narrow.page(0).unwrap(), 20.0, 20.0, 80.0, 100.0);
        assert_rect(narrow.page(1).unwrap(), 20.0, 130.0, 80.0, 100.0);
        assert_eq!(narrow.content_size(), (120.0, 250.0));
        assert_eq!(narrow.max_scroll_x(), 20.0);
        assert_eq!(narrow.max_scroll_y(), 0.0);
        // Margine negativo e spazio enorme restano finiti e coerenti.
        let odd = Layout::new(&doc, 1.0, 300.0, 300.0, LayoutConfig::new(-5.0, 1000.0));
        assert_eq!(odd.margin(), 0.0);
        assert_eq!(odd.gap(), 1000.0);
        assert_rect(odd.page(0).unwrap(), 110.0, 0.0, 80.0, 100.0);
        assert_rect(odd.page(1).unwrap(), 110.0, 1100.0, 80.0, 100.0);
        assert_eq!(odd.max_scroll_y(), 900.0);
        // Documento vuoto: contenuto 0×0.
        let empty = Layout::new(&Document::default(), 1.0, 300.0, 300.0, CFG);
        assert_eq!(empty.content_size(), (300.0, 0.0));
        assert_eq!(empty.max_scroll_x(), 0.0);
        assert_eq!(empty.max_scroll_y(), 0.0);
        assert_eq!(empty.visible_rect(0.0, 0.0), Rect::new(0.0, 0.0, 300.0, 0.0));
    }

    #[test]
    fn punto_della_pagina_sotto_il_puntatore() {
        let doc = Document::uniform(1, 800.0, 1000.0);
        let l = Layout::new(&doc, 1.0, 1000.0, 800.0, CFG);
        // Pagina x 100..900, y 24..1024. Puntatore (300, 224) → pagina (200, 200).
        assert_eq!(
            l.page_point_at(0.0, 0.0, 300.0, 224.0),
            Some(PagePoint { page: 0, x: 200.0, y: 200.0 })
        );
        // Con scorrimento verticale 200: il puntatore cade più in basso nella pagina.
        assert_eq!(
            l.page_point_at(0.0, 200.0, 300.0, 24.0),
            Some(PagePoint { page: 0, x: 200.0, y: 200.0 })
        );
        // Margine in alto e a sinistra: nessuna pagina.
        assert_eq!(l.page_point_at(0.0, 0.0, 300.0, 10.0), None);
        assert_eq!(l.page_point_at(0.0, 0.0, 50.0, 224.0), None);
        // Bordo destro escluso, sinistro incluso.
        assert_eq!(l.page_point_at(0.0, 0.0, 900.0, 224.0), None);
        assert_eq!(l.page_point_at(0.0, 0.0, 100.0, 24.0), Some(PagePoint { page: 0, x: 0.0, y: 0.0 }));
        // Puntatore non finito.
        assert_eq!(l.page_point_at(0.0, 0.0, f32::NAN, 224.0), None);
        // A 200% la coordinata naturale è metà di quella a schermo.
        let z2 = Layout::new(&doc, 2.0, 1000.0, 800.0, CFG);
        // Pagina x 24..1624, y 24..2024 a schermo (con margine).
        let p = z2.page_point_at(0.0, 0.0, 224.0, 424.0).unwrap();
        assert_eq!(p, PagePoint { page: 0, x: 100.0, y: 200.0 });
        // Su più pagine sceglie quella sotto il puntatore.
        let multi = Document::uniform(3, 500.0, 500.0);
        let ml = Layout::new(&multi, 1.0, 500.0, 400.0, LayoutConfig::new(0.0, 0.0));
        let p = ml.page_point_at(0.0, 520.0, 10.0, 10.0).unwrap();
        assert_eq!(p.page, 1);
        assert_eq!((p.x, p.y), (10.0, 30.0));
        // Nel buco fra due pagine: nessuna.
        let spaced = Layout::new(&multi, 1.0, 500.0, 400.0, LayoutConfig::new(0.0, 100.0));
        // Pagina 0: y 0..500, pagina 1: y 600..1100.
        assert_eq!(spaced.page_point_at(0.0, 0.0, 10.0, 550.0), None);
    }

    #[test]
    fn zoom_attorno_al_puntatore() {
        let doc = Document::uniform(1, 800.0, 1000.0);
        let cfg = LayoutConfig::new(0.0, 0.0);
        let mut v = View::new();
        v.set_zoom(1.0);
        // Area 1000×800: pagina centrata x 100..900, y 0..1000. Puntatore (300, 200).
        let z = v.zoom_at(2.0, 300.0, 200.0, &doc, 1000.0, 800.0, cfg);
        assert!(close(z, 2.0));
        assert_eq!(v.mode(), ZoomMode::Manual);
        assert!(!v.is_fit());
        let l = v.layout(&doc, 1000.0, 800.0, cfg);
        let p = l.page(0).unwrap();
        // Pagina 1600×2000 più larga dell'area: x = 0, y = 0; massimi scroll (600, 1200).
        assert_rect(p, 0.0, 0.0, 1600.0, 2000.0);
        // Il punto naturale (200, 200) deve restare sotto (300, 200):
        // scroll_x = 0 + 200*2 - 300 = 100; scroll_y = 0 + 200*2 - 200 = 200.
        assert_eq!(v.scroll(), (100.0, 200.0));
        // Verifica diretta con page_point_at sul nuovo layout.
        assert_eq!(
            l.page_point_at(v.scroll().0, v.scroll().1, 300.0, 200.0),
            Some(PagePoint { page: 0, x: 200.0, y: 200.0 })
        );

        // Rimpicciolendo si torna a vedere il punto sotto il puntatore.
        let z = v.zoom_at(0.5, 300.0, 200.0, &doc, 1000.0, 800.0, cfg);
        assert!(close(z, 1.0));
        let l = v.layout(&doc, 1000.0, 800.0, cfg);
        assert_eq!(
            l.page_point_at(v.scroll().0, v.scroll().1, 300.0, 200.0),
            Some(PagePoint { page: 0, x: 200.0, y: 200.0 })
        );

        // Su una pagina successiva con margine.
        let multi = Document::uniform(3, 500.0, 500.0);
        let mcfg = LayoutConfig::new(10.0, 10.0);
        let mut mv = View::new();
        mv.set_zoom(1.0);
        // Pagina 1: x 10..510, y 520..1020. Area 520×600 con scroll (0, 500).
        mv.set_scroll(0.0, 500.0);
        // Puntatore (10, 20) sul contenuto (10, 520) = angolo alto sinistro pagina 1.
        let anchor = Layout::new(&multi, 1.0, 520.0, 600.0, mcfg)
            .page_point_at(0.0, 500.0, 10.0, 20.0);
        assert_eq!(anchor, Some(PagePoint { page: 1, x: 0.0, y: 0.0 }));
        let z = mv.zoom_at(2.0, 10.0, 20.0, &multi, 520.0, 600.0, mcfg);
        assert!(close(z, 2.0));
        let l2 = mv.layout(&multi, 520.0, 600.0, mcfg);
        // Il punto (0,0) della pagina 1 deve restare sotto (10,20).
        assert!(close(l2.page(1).unwrap().x - mv.scroll().0 + 0.0, 10.0));
        assert!(close(l2.page(1).unwrap().y - mv.scroll().1 + 0.0, 20.0));

        // Puntatore nel margine: lo zoom cambia, lo scorrimento resta (limitato).
        let mut ev = View::new();
        ev.set_zoom(1.0);
        let z = ev.zoom_at(2.0, 300.0, 5.0, &doc, 1000.0, 800.0, LayoutConfig::new(24.0, 12.0));
        assert!(close(z, 2.0));
        assert_eq!(ev.scroll(), (0.0, 0.0));

        // Fattore non valido: non cambia nulla (nemmeno modalità o scorrimento).
        assert_eq!(v.zoom_at(f32::NAN, 10.0, 10.0, &doc, 1000.0, 800.0, cfg), v.zoom());
        assert_eq!(v.zoom_at(0.0, 10.0, 10.0, &doc, 1000.0, 800.0, cfg), v.zoom());
        assert_eq!(v.zoom_at(-1.0, 10.0, 10.0, &doc, 1000.0, 800.0, cfg), v.zoom());
        assert_eq!(v.zoom_at(f32::INFINITY, 10.0, 10.0, &doc, 1000.0, 800.0, cfg), v.zoom());

        // Puntatore non finito: si usa il centro dell'area.
        let mut nv = View::new();
        nv.set_zoom(1.0);
        let z = nv.zoom_at(2.0, f32::NAN, f32::NAN, &doc, 1000.0, 800.0, cfg);
        assert!(close(z, 2.0));

        // Estremi: 10% e 800%.
        let mut xv = View::new();
        xv.set_zoom(1.0);
        assert_eq!(xv.zoom_at(100.0, 300.0, 200.0, &doc, 1000.0, 800.0, cfg), MAX_ZOOM);
        assert_eq!(xv.zoom_at(0.0001, 300.0, 200.0, &doc, 1000.0, 800.0, cfg), MIN_ZOOM);
        // Anche sugli estremi lo scorrimento resta nei limiti.
        let lx = xv.layout(&doc, 1000.0, 800.0, cfg);
        assert!(xv.scroll().0 >= 0.0 && xv.scroll().0 <= lx.max_scroll_x());
        assert!(xv.scroll().1 >= 0.0 && xv.scroll().1 <= lx.max_scroll_y());
    }

    #[test]
    fn zoom_to_mantiene_il_punto_e_non_tocca_la_modalita_se_non_cambia() {
        let doc = Document::uniform(1, 800.0, 600.0);
        let cfg = LayoutConfig::new(0.0, 0.0);
        let mut v = View::new();
        v.sync(&doc, 448.0, 348.0, LayoutConfig::new(24.0, 0.0));
        assert_eq!(v.mode(), ZoomMode::FitWidth);
        assert!(close(v.zoom(), 400.0 / 800.0));
        // Stesso zoom: resta in adattamento.
        let z = v.zoom_to(v.zoom(), 200.0, 150.0, &doc, 400.0, 300.0, cfg);
        assert_eq!(z, v.zoom());
        assert!(v.is_fit());
        // Nuovo valore: esce dall'adattamento e tiene fermo il punto naturale (200, 100),
        // che a zoom 0.5 con la pagina 0..400×0..300 sta sotto il puntatore (100, 50).
        let z = v.zoom_to(2.0, 100.0, 50.0, &doc, 400.0, 300.0, cfg);
        assert!(close(z, 2.0));
        assert_eq!(v.mode(), ZoomMode::Manual);
        let l = v.layout(&doc, 400.0, 300.0, cfg);
        let p = l.page(0).unwrap();
        let screen_x = p.x + 200.0 * 2.0 - v.scroll().0;
        let screen_y = p.y + 100.0 * 2.0 - v.scroll().1;
        assert!(close(screen_x, 100.0));
        assert!(close(screen_y, 50.0));
        // Oltre gli estremi: limitato.
        assert_eq!(v.zoom_to(100.0, 100.0, 50.0, &doc, 400.0, 300.0, cfg), MAX_ZOOM);
        assert_eq!(v.zoom_to(0.001, 100.0, 50.0, &doc, 400.0, 300.0, cfg), MIN_ZOOM);
        // Area nulla: applica lo zoom limite senza coordinare il puntatore.
        let mut av = View::new();
        av.set_zoom(1.0);
        assert_eq!(av.zoom_to(2.0, 10.0, 10.0, &doc, 0.0, 0.0, cfg), 2.0);
        assert_eq!(av.mode(), ZoomMode::Manual);
    }

    #[test]
    fn stato_adattato_e_scatti_di_zoom() {
        let doc = Document::uniform(2, 800.0, 1000.0);
        let cfg = LayoutConfig::new(20.0, 10.0);
        let mut v = View::new();
        assert_eq!(v.mode(), ZoomMode::FitWidth);
        assert!(v.is_fit());
        // Primo sync adatta alla larghezza: 800 riempie 1000-40 = 960 → 1.2.
        v.sync(&doc, 1000.0, 700.0, cfg);
        assert!(close(v.zoom(), 1.2));
        // Area diversa: si riadatta e lo scorrimento viene limitato.
        v.set_scroll(0.0, 99999.0);
        v.sync(&doc, 600.0, 700.0, cfg);
        assert!(close(v.zoom(), 560.0 / 800.0));
        let l = v.layout(&doc, 600.0, 700.0, cfg);
        assert!(close(v.scroll().1, l.max_scroll_y()));
        // Adatta all'area: larghezza 560/800=0.7, altezza 660/1000=0.66 → 0.66.
        v.fit_area();
        let l = v.sync(&doc, 600.0, 700.0, cfg);
        assert!(close(v.zoom(), 0.66));
        assert!(close(l.zoom(), 0.66));
        // Zoom manuale: niente più adattamento, anche cambiando area.
        v.set_zoom(2.0);
        v.sync(&doc, 4000.0, 4000.0, cfg);
        assert_eq!(v.zoom(), 2.0);
        assert_eq!(v.mode(), ZoomMode::Manual);
        // Scatti di zoom limitati.
        v.set_zoom(1.0);
        assert!(close(v.zoom_in(), ZOOM_STEP));
        assert!(close(v.zoom_out(), 1.0));
        v.set_zoom(MAX_ZOOM);
        assert_eq!(v.zoom_in(), MAX_ZOOM);
        v.set_zoom(MIN_ZOOM);
        assert_eq!(v.zoom_out(), MIN_ZOOM);
        // Ritorno all'adattamento alla larghezza.
        v.fit_width();
        v.sync(&doc, 1000.0, 700.0, cfg);
        assert!(close(v.zoom(), 1.2));
        // Home/Fine mantengono lo scorrimento orizzontale.
        let mut hv = View::new();
        hv.set_zoom(2.0);
        let hl = hv.layout(&Document::uniform(1, 800.0, 1000.0), 1000.0, 800.0, cfg);
        hv.set_scroll(100.0, 500.0);
        hv.home();
        assert_eq!(hv.scroll(), (100.0, 0.0));
        hv.end(&hl);
        assert_eq!(hv.scroll(), (100.0, hl.max_scroll_y()));
    }

    #[test]
    fn scala_logaritmica_condivisa_con_il_visualizzatore_immagini() {
        // Le funzioni di zoom riusate da `image_view` restano coerenti anche nel modulo PDF.
        assert_eq!(zoom_to_fraction(MIN_ZOOM), 0.0);
        assert!((zoom_to_fraction(MAX_ZOOM) - 1.0).abs() < 1e-5);
        assert!((fraction_to_zoom(0.0) - MIN_ZOOM).abs() < 1e-6);
        assert!((fraction_to_zoom(1.0) - MAX_ZOOM).abs() < 1e-4);
        let f100 = zoom_to_fraction(1.0);
        assert!(f100 > 0.5 && f100 < 0.6);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
        assert_eq!(clamp_zoom(0.0), MIN_ZOOM);
        assert_eq!(clamp_zoom(99.0), MAX_ZOOM);
        let x = 100.0;
        let w = 200.0;
        let mid = slider_zoom_at(x + w / 2.0, x, w);
        assert!((mid - (MIN_ZOOM * MAX_ZOOM).sqrt()).abs() < 1e-4);
        assert!((slider_thumb_x(mid, x, w) - (x + w / 2.0)).abs() < 1e-3);
    }
}
