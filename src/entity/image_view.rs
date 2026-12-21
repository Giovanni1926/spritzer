//! Regole pure del visualizzatore di immagini: scala di adattamento all'area, zoom reale in
//! percentuale (100% = un pixel dell'immagine per pixel DIP, intervallo 10%–800%), limiti di
//! scorrimento, riquadro visibile, minimappa e conversione punto della minimappa → scorrimento.

use crate::entity::geom::Rect;

/// Zoom minimo (10%) e massimo (800%) del visualizzatore.
pub const MIN_ZOOM: f32 = 0.10;
pub const MAX_ZOOM: f32 = 8.0;
/// Fattore di uno scatto di zoom (`Ctrl+=` / `Ctrl+-`).
pub const ZOOM_STEP: f32 = 1.25;
/// Dimensione massima della minimappa (DIP), margine dai bordi del corpo e spessore della
/// striscia di una scrollbar (come in `image.rs`).
pub const MINIMAP_MAX_W: f32 = 160.0;
pub const MINIMAP_MAX_H: f32 = 120.0;
pub const MINIMAP_MARGIN: f32 = 10.0;
pub const SCROLLBAR_BAND: f32 = 10.0;

/// Limita lo zoom all'intervallo 10%–800%; un valore non finito torna a 100%.
pub fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() { zoom.clamp(MIN_ZOOM, MAX_ZOOM) } else { 1.0 }
}

/// Frazione (0..=1) del cursore dello zoom lungo la sua traccia, in scala logaritmica fra
/// 10% e 800%: così 100% sta poco oltre la metà e i valori utili (10%–200%) hanno più spazio.
pub fn zoom_to_fraction(zoom: f32) -> f32 {
    let z = clamp_zoom(zoom);
    (z / MIN_ZOOM).ln() / (MAX_ZOOM / MIN_ZOOM).ln()
}

/// Zoom (10%–800%) corrispondente alla frazione `f` (0..=1) della traccia dello zoom.
pub fn fraction_to_zoom(f: f32) -> f32 {
    let t = if f.is_finite() { f.clamp(0.0, 1.0) } else { 0.0 };
    clamp_zoom(MIN_ZOOM * (MAX_ZOOM / MIN_ZOOM).powf(t))
}

/// Posizione x del pollice lungo la corsa `x..x+w` della traccia dello zoom.
pub fn slider_thumb_x(zoom: f32, x: f32, w: f32) -> f32 {
    x + w * zoom_to_fraction(zoom)
}

/// Zoom corrispondente a un click o trascinamento in `px` sulla traccia `x..x+w`: un click
/// sulla traccia porta lo zoom lì (scala logaritmica); fuori dalla traccia si limita agli estremi.
pub fn slider_zoom_at(px: f32, x: f32, w: f32) -> f32 {
    if !(w > 0.0 && w.is_finite() && px.is_finite() && x.is_finite()) {
        return 1.0;
    }
    fraction_to_zoom((px - x) / w)
}

/// Zoom che adatta un'immagine di `img_w`×`img_h` pixel naturali dentro l'area, lasciando
/// `margin` DIP attorno; non ingrandisce oltre il 100%. Immagine o area non valide → 100%.
/// Il risultato resta nell'intervallo 10%–800%: un'immagine enorme si ferma al 10%.
pub fn fit_zoom(img_w: f32, img_h: f32, area_w: f32, area_h: f32, margin: f32) -> f32 {
    if !(img_w > 0.0 && img_h > 0.0 && area_w > 0.0 && area_h > 0.0) {
        return 1.0;
    }
    let m = if margin.is_finite() { margin.max(0.0) } else { 0.0 };
    let aw = area_w - 2.0 * m;
    let ah = area_h - 2.0 * m;
    // Area più stretta del doppio margine: il margine si annulla invece di lasciare zero spazio.
    let aw = if aw > 0.0 { aw } else { area_w };
    let ah = if ah > 0.0 { ah } else { area_h };
    clamp_zoom((aw / img_w).min(ah / img_h).min(1.0))
}

/// Limita uno scorrimento fra 0 e `max` (anche con `max` negativo o valori non finiti).
pub fn clamp_scroll(value: f32, max: f32) -> f32 {
    let hi = if max.is_finite() { max.max(0.0) } else { 0.0 };
    if value.is_finite() { value.clamp(0.0, hi) } else if value > 0.0 { hi } else { 0.0 }
}

/// Geometria dell'immagine a uno zoom dentro l'area visibile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    /// Dimensione a schermo dell'immagine (pixel naturali × zoom), in DIP.
    pub width: f32,
    pub height: f32,
    /// Scorrimento massimo nelle due direzioni (0 se l'immagine sta tutta nell'area).
    pub max_scroll_x: f32,
    pub max_scroll_y: f32,
}

impl Metrics {
    /// Geometria di un'immagine di `img_w`×`img_h` pixel naturali a `zoom` (limitato a
    /// 10%–800%) in un'area `view_w`×`view_h`. Pixel naturali non validi → geometria vuota.
    pub fn new(img_w: f32, img_h: f32, zoom: f32, view_w: f32, view_h: f32) -> Self {
        let z = clamp_zoom(zoom);
        let (width, height) = if img_w > 0.0 && img_h > 0.0 && img_w.is_finite() && img_h.is_finite() {
            (img_w * z, img_h * z)
        } else {
            (0.0, 0.0)
        };
        let vw = view_w.max(0.0);
        let vh = view_h.max(0.0);
        Self { width, height, max_scroll_x: (width - vw).max(0.0), max_scroll_y: (height - vh).max(0.0) }
    }

    /// Origine dell'immagine nell'area (rispetto all'angolo in alto a sinistra): centrata lungo
    /// l'asse in cui sta tutta nell'area, altrimenti spostata da `scroll` (limitato ai massimi).
    pub fn origin(&self, view_w: f32, view_h: f32, scroll_x: f32, scroll_y: f32) -> (f32, f32) {
        let vw = view_w.max(0.0);
        let vh = view_h.max(0.0);
        let x = if self.width <= vw {
            (vw - self.width) / 2.0
        } else {
            -clamp_scroll(scroll_x, self.max_scroll_x)
        };
        let y = if self.height <= vh {
            (vh - self.height) / 2.0
        } else {
            -clamp_scroll(scroll_y, self.max_scroll_y)
        };
        (x, y)
    }

    /// Parte dell'immagine che sta nell'area visibile, in DIP e in coordinate dell'immagine a
    /// schermo (0..`width`, 0..`height`). Se l'immagine sta tutta nell'area è l'immagine intera.
    pub fn visible_in_image(&self, view_w: f32, view_h: f32, scroll_x: f32, scroll_y: f32) -> Rect {
        let vw = view_w.max(0.0);
        let vh = view_h.max(0.0);
        if self.width <= 0.0 || self.height <= 0.0 {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let (w, x) = if self.width > vw {
            (vw, clamp_scroll(scroll_x, self.max_scroll_x))
        } else {
            (self.width, 0.0)
        };
        let (h, y) = if self.height > vh {
            (vh, clamp_scroll(scroll_y, self.max_scroll_y))
        } else {
            (self.height, 0.0)
        };
        Rect::new(x, y, w.min(self.width), h.min(self.height))
    }

    /// Riquadro della vista dentro la minimappa, in frazioni della mappa (0..=1): la mappa
    /// mostra tutta l'immagine, il riquadro la parte che sta nell'area.
    pub fn minimap_rect(&self, view_w: f32, view_h: f32, scroll_x: f32, scroll_y: f32) -> Rect {
        if self.width <= 0.0 || self.height <= 0.0 {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let v = self.visible_in_image(view_w, view_h, scroll_x, scroll_y);
        Rect::new(v.x / self.width, v.y / self.height, (v.w / self.width).clamp(0.0, 1.0), (v.h / self.height).clamp(0.0, 1.0))
    }

    /// Scorrimento che centra l'area visibile sul punto `(fx, fy)` dell'immagine, in frazioni
    /// della minimappa (0..=1), limitato ai limiti di scorrimento.
    pub fn scroll_for_fraction(&self, fx: f32, fy: f32, view_w: f32, view_h: f32) -> (f32, f32) {
        let fx = if fx.is_finite() { fx.clamp(0.0, 1.0) } else { 0.0 };
        let fy = if fy.is_finite() { fy.clamp(0.0, 1.0) } else { 0.0 };
        let sx = (fx * self.width - view_w.max(0.0) / 2.0).clamp(0.0, self.max_scroll_x);
        let sy = (fy * self.height - view_h.max(0.0) / 2.0).clamp(0.0, self.max_scroll_y);
        (sx, sy)
    }

    /// True se l'immagine supera l'area visibile in almeno una direzione: serve la minimappa.
    pub fn scrollable(&self) -> bool {
        self.max_scroll_x > 0.0 || self.max_scroll_y > 0.0
    }

    /// Riquadro della vista dentro la minimappa `map` (coordinate finestra): le frazioni di
    /// [`Metrics::minimap_rect`] riportate sui pixel della mappa, limitate alla mappa stessa.
    pub fn minimap_viewport(&self, map: Rect, view_w: f32, view_h: f32, scroll_x: f32, scroll_y: f32) -> Rect {
        if !(map.w > 0.0 && map.h > 0.0) {
            return Rect::new(map.x, map.y, 0.0, 0.0);
        }
        let f = self.minimap_rect(view_w, view_h, scroll_x, scroll_y);
        let x0 = (map.x + f.x * map.w).clamp(map.x, map.x + map.w);
        let y0 = (map.y + f.y * map.h).clamp(map.y, map.y + map.h);
        let x1 = (map.x + (f.x + f.w) * map.w).clamp(x0, map.x + map.w);
        let y1 = (map.y + (f.y + f.h) * map.h).clamp(y0, map.y + map.h);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// Rettangolo della minimappa in basso a destra del corpo `body` (coordinate finestra):
/// l'anteprima dell'intera immagine `img_w`×`img_h` pixel naturali con le stesse proporzioni,
/// al massimo circa [`MINIMAP_MAX_W`]×[`MINIMAP_MAX_H`] DIP e comunque dentro il corpo, a
/// [`MINIMAP_MARGIN`] DIP dai bordi: a sinistra e sopra la striscia di [`SCROLLBAR_BAND`] DIP
/// della scrollbar verticale/orizzontale quando visibili (`vbar`/`hbar`). `None` se immagine o
/// corpo non sono validi o se il corpo è troppo piccolo per contenerla.
pub fn minimap_frame(body: Rect, img_w: f32, img_h: f32, vbar: bool, hbar: bool) -> Option<Rect> {
    if !(body.w > 0.0
        && body.h > 0.0
        && body.w.is_finite()
        && body.h.is_finite()
        && img_w > 0.0
        && img_h > 0.0
        && img_w.is_finite()
        && img_h.is_finite())
    {
        return None;
    }
    let right_gap = MINIMAP_MARGIN + if vbar { SCROLLBAR_BAND } else { 0.0 };
    let bottom_gap = MINIMAP_MARGIN + if hbar { SCROLLBAR_BAND } else { 0.0 };
    let avail_w = body.w - MINIMAP_MARGIN - right_gap;
    let avail_h = body.h - MINIMAP_MARGIN - bottom_gap;
    if !(avail_w > 0.0 && avail_h > 0.0) {
        return None;
    }
    let scale = (MINIMAP_MAX_W / img_w).min(MINIMAP_MAX_H / img_h).min(avail_w / img_w).min(avail_h / img_h);
    let (w, h) = (img_w * scale, img_h * scale);
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let x = body.x + body.w - right_gap - w;
    let y = body.y + body.h - bottom_gap - h;
    Some(Rect::new(x, y, w, h))
}

/// Scorrimento che centra l'area visibile sul punto `(fx, fy)` della minimappa, in frazioni
/// (0..=1) dell'immagine. Scorciatoia su [`Metrics::scroll_for_fraction`].
pub fn scroll_for_minimap(fx: f32, fy: f32, img_w: f32, img_h: f32, zoom: f32, view_w: f32, view_h: f32) -> (f32, f32) {
    Metrics::new(img_w, img_h, zoom, view_w, view_h).scroll_for_fraction(fx, fy, view_w, view_h)
}

/// Scorrimento per un punto `(x, y)` in coordinate della finestra sulla minimappa `map`.
pub fn scroll_for_minimap_at(map: Rect, x: f32, y: f32, img_w: f32, img_h: f32, zoom: f32, view_w: f32, view_h: f32) -> (f32, f32) {
    if map.w <= 0.0 || map.h <= 0.0 {
        return (0.0, 0.0);
    }
    scroll_for_minimap((x - map.x) / map.w, (y - map.y) / map.h, img_w, img_h, zoom, view_w, view_h)
}

/// Stato del visualizzatore di immagini: zoom reale in percentuale (10%–800%), scorrimento e
/// modalità «adattato all'area», attiva all'apertura e dopo `Ctrl+0` finché l'utente non cambia
/// lo zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    zoom: f32,
    scroll_x: f32,
    scroll_y: f32,
    fit: bool,
    /// Ultime dimensioni (immagine, area) per cui è stato calcolato l'adattamento.
    fit_image: (f32, f32),
    fit_area: (f32, f32),
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub fn new() -> Self {
        Self { zoom: 1.0, scroll_x: 0.0, scroll_y: 0.0, fit: true, fit_image: (0.0, 0.0), fit_area: (0.0, 0.0) }
    }

    /// Zoom corrente (1 = 100%).
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Scorrimento corrente in DIP lungo l'immagine a schermo.
    pub fn scroll(&self) -> (f32, f32) {
        (self.scroll_x, self.scroll_y)
    }

    /// True se lo stato segue l'adattamento all'area (apertura o `Ctrl+0`).
    pub fn is_fit(&self) -> bool {
        self.fit
    }

    /// Imposta lo scorrimento grezzo; va limitato con [`State::clamp`] o al disegno.
    pub fn set_scroll(&mut self, x: f32, y: f32) {
        self.scroll_x = x;
        self.scroll_y = y;
    }

    /// Limita lo scorrimento ai massimi della geometria `m`.
    pub fn clamp(&mut self, m: &Metrics) {
        self.scroll_x = clamp_scroll(self.scroll_x, m.max_scroll_x);
        self.scroll_y = clamp_scroll(self.scroll_y, m.max_scroll_y);
    }

    /// Aggiunge uno scorrimento, limitato subito ai massimi della geometria `m`.
    pub fn scroll_by(&mut self, dx: f32, dy: f32, m: &Metrics) {
        let (dx, dy) = if dx.is_finite() && dy.is_finite() { (dx, dy) } else { (0.0, 0.0) };
        self.scroll_x = clamp_scroll(self.scroll_x + dx, m.max_scroll_x);
        self.scroll_y = clamp_scroll(self.scroll_y + dy, m.max_scroll_y);
    }

    /// Torna all'adattamento all'area (`Ctrl+0`): scorrimento in cima e zoom ricalcolato da
    /// [`State::sync_fit`] quando immagine e area sono note.
    pub fn request_fit(&mut self) {
        self.fit = true;
        self.fit_image = (0.0, 0.0);
        self.fit_area = (0.0, 0.0);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
    }

    /// Se lo stato è in adattamento e immagine o area sono cambiate dall'ultimo calcolo, aggiorna
    /// lo zoom con [`fit_zoom`]. True se ha ricalcolato lo zoom.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_fit(&mut self, img_w: f32, img_h: f32, area_w: f32, area_h: f32, margin: f32) -> bool {
        if !self.fit || !(img_w > 0.0 && img_h > 0.0 && area_w > 0.0 && area_h > 0.0) {
            return false;
        }
        if self.fit_image == (img_w, img_h) && self.fit_area == (area_w, area_h) {
            return false;
        }
        self.fit_image = (img_w, img_h);
        self.fit_area = (area_w, area_h);
        self.zoom = fit_zoom(img_w, img_h, area_w, area_h, margin);
        true
    }

    /// Fissa uno zoom esplicito (limitato a 10%–800%) ed esce dall'adattamento.
    pub fn set_zoom(&mut self, zoom: f32) -> f32 {
        self.zoom = clamp_zoom(zoom);
        self.fit = false;
        self.fit_image = (0.0, 0.0);
        self.fit_area = (0.0, 0.0);
        self.zoom
    }

    /// Uno scatto di zoom in avanti (`Ctrl+=`).
    pub fn zoom_in(&mut self) -> f32 {
        self.set_zoom(self.zoom * ZOOM_STEP)
    }

    /// Uno scatto di zoom indietro (`Ctrl+-`).
    pub fn zoom_out(&mut self) -> f32 {
        self.set_zoom(self.zoom / ZOOM_STEP)
    }

    /// Cambia lo zoom di `factor` mantenendo fermo il punto `(px, py)` (coordinate relative
    /// all'area visibile) dell'immagine sotto di esso: per `Ctrl+rotella` e gesti di zoom.
    #[allow(clippy::too_many_arguments)]
    pub fn zoom_at(&mut self, factor: f32, px: f32, py: f32, img_w: f32, img_h: f32, area_w: f32, area_h: f32) -> f32 {
        if !(img_w > 0.0 && img_h > 0.0 && area_w > 0.0 && area_h > 0.0) || !factor.is_finite() || factor <= 0.0 {
            return self.zoom;
        }
        let old = Metrics::new(img_w, img_h, self.zoom, area_w, area_h);
        let (ox, oy) = old.origin(area_w, area_h, self.scroll_x, self.scroll_y);
        let fx = if old.width > 0.0 { (px - ox) / old.width } else { 0.0 };
        let fy = if old.height > 0.0 { (py - oy) / old.height } else { 0.0 };
        let zoom = self.set_zoom(self.zoom * factor);
        let new = Metrics::new(img_w, img_h, zoom, area_w, area_h);
        self.scroll_x = clamp_scroll(fx * new.width - px, new.max_scroll_x);
        self.scroll_y = clamp_scroll(fy * new.height - py, new.max_scroll_y);
        zoom
    }

    /// Porta lo zoom esattamente a `zoom` (limitato a 10%–800%) mantenendo fermo il punto
    /// `(px, py)` dell'area visibile sotto il cursore (per il cursore dello zoom e la tastiera).
    /// Se il valore non cambia lascia anche la modalità di adattamento com'è.
    #[allow(clippy::too_many_arguments)]
    pub fn zoom_to(&mut self, zoom: f32, px: f32, py: f32, img_w: f32, img_h: f32, area_w: f32, area_h: f32) -> f32 {
        let target = clamp_zoom(zoom);
        if !(img_w > 0.0 && img_h > 0.0 && area_w > 0.0 && area_h > 0.0)
            || !(self.zoom > 0.0 && self.zoom.is_finite())
        {
            return self.set_zoom(target);
        }
        if (target - self.zoom).abs() < 1e-6 {
            return self.zoom;
        }
        self.zoom_at(target / self.zoom, px, py, img_w, img_h, area_w, area_h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_limitato_tra_10_e_800_percento() {
        assert_eq!(clamp_zoom(0.01), MIN_ZOOM);
        assert_eq!(clamp_zoom(99.0), MAX_ZOOM);
        assert_eq!(clamp_zoom(1.0), 1.0);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
    }

    #[test]
    fn scala_di_adattamento() {
        // Immagine 800×600 in area 400×300: adatta a 400/800 = 0.5 con margine 0.
        assert!((fit_zoom(800.0, 600.0, 400.0, 300.0, 0.0) - 0.5).abs() < 1e-4);
        // Il margine toglie 2*margine all'area disponibile.
        assert!((fit_zoom(800.0, 600.0, 448.0, 348.0, 24.0) - 0.5).abs() < 1e-4);
        // Un'immagine piccola non viene ingrandita oltre il 100%.
        assert_eq!(fit_zoom(100.0, 50.0, 400.0, 300.0, 24.0), 1.0);
        // Area non valida o immagine vuota: 100%.
        assert_eq!(fit_zoom(800.0, 600.0, 0.0, 300.0, 24.0), 1.0);
        assert_eq!(fit_zoom(0.0, 600.0, 400.0, 300.0, 24.0), 1.0);
        // Immagine enorme: non scende sotto il 10%.
        assert_eq!(fit_zoom(100000.0, 100000.0, 400.0, 300.0, 24.0), MIN_ZOOM);
    }

    #[test]
    fn zoom_reale_un_pixel_per_dip_al_100_percento() {
        let m = Metrics::new(200.0, 100.0, 1.0, 400.0, 300.0);
        assert_eq!((m.width, m.height), (200.0, 100.0));
        // 200% = il doppio, non dipende da un fattore di adattamento.
        let m2 = Metrics::new(200.0, 100.0, 2.0, 400.0, 300.0);
        assert_eq!((m2.width, m2.height), (400.0, 200.0));
        // Fuori intervallo: limitato a 800% / 10%.
        let max = Metrics::new(100.0, 100.0, 100.0, 50.0, 50.0);
        assert_eq!((max.width, max.height), (800.0, 800.0));
        let min = Metrics::new(100.0, 100.0, 0.001, 50.0, 50.0);
        assert!((min.width - 10.0).abs() < 1e-4);
    }

    #[test]
    fn limiti_di_scorrimento_e_centratura() {
        let m = Metrics::new(1000.0, 500.0, 1.0, 400.0, 300.0);
        assert_eq!((m.max_scroll_x, m.max_scroll_y), (600.0, 200.0));
        // Più grande dell'area: origine = -scorrimento, limitato.
        assert_eq!(m.origin(400.0, 300.0, 0.0, 0.0), (0.0, 0.0));
        assert_eq!(m.origin(400.0, 300.0, 100.0, 50.0), (-100.0, -50.0));
        assert_eq!(m.origin(400.0, 300.0, 999.0, 999.0), (-600.0, -200.0));
        assert_eq!(m.origin(400.0, 300.0, -50.0, -50.0), (0.0, 0.0));
        // Più piccola dell'area: centrata e nessuno scorrimento.
        let s = Metrics::new(100.0, 50.0, 1.0, 400.0, 300.0);
        assert_eq!((s.max_scroll_x, s.max_scroll_y), (0.0, 0.0));
        assert_eq!(s.origin(400.0, 300.0, 100.0, 100.0), (150.0, 125.0));
        // Un asse dentro l'area e uno no.
        let mix = Metrics::new(100.0, 500.0, 1.0, 400.0, 300.0);
        assert_eq!(mix.origin(400.0, 300.0, 99.0, 50.0), (150.0, -50.0));
    }

    #[test]
    fn riquadro_visibile() {
        let m = Metrics::new(1000.0, 500.0, 1.0, 400.0, 300.0);
        assert_eq!(m.visible_in_image(400.0, 300.0, 0.0, 0.0), Rect::new(0.0, 0.0, 400.0, 300.0));
        assert_eq!(m.visible_in_image(400.0, 300.0, 250.0, 50.0), Rect::new(250.0, 50.0, 400.0, 300.0));
        // Oltre il fondo si limita all'ultima porzione.
        assert_eq!(m.visible_in_image(400.0, 300.0, 9999.0, 9999.0), Rect::new(600.0, 200.0, 400.0, 300.0));
        // Immagine tutta dentro: intera e ancorata a zero.
        let s = Metrics::new(100.0, 50.0, 1.0, 400.0, 300.0);
        assert_eq!(s.visible_in_image(400.0, 300.0, 50.0, 50.0), Rect::new(0.0, 0.0, 100.0, 50.0));
    }

    #[test]
    fn riquadro_della_minimappa() {
        // Tutta l'immagine visibile: riquadro intero.
        let s = Metrics::new(100.0, 50.0, 1.0, 400.0, 300.0);
        assert_eq!(s.minimap_rect(400.0, 300.0, 0.0, 0.0), Rect::new(0.0, 0.0, 1.0, 1.0));
        // A zoom 200% (immagine 2000×1000) in area 400×300: 400/2000 = 0.2 in larghezza,
        // 300/1000 = 0.3 in altezza.
        let z = Metrics::new(1000.0, 500.0, 2.0, 400.0, 300.0);
        let r = z.minimap_rect(400.0, 300.0, 0.0, 0.0);
        assert!((r.x - 0.0).abs() < 1e-4 && (r.w - 0.2).abs() < 1e-4);
        assert!((r.y - 0.0).abs() < 1e-4 && (r.h - 0.3).abs() < 1e-4);
        let r2 = z.minimap_rect(400.0, 300.0, 1000.0, 500.0);
        assert!((r2.x - 0.5).abs() < 1e-4 && (r2.y - 0.5).abs() < 1e-4);
        // Geometria vuota: nessun riquadro.
        assert_eq!(Metrics::default().minimap_rect(400.0, 300.0, 0.0, 0.0), Rect::new(0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn punto_della_minimappa_diventa_scorrimento() {
        // 1000×500 a 100% in area 400×300 (max 600, 200).
        let m = Metrics::new(1000.0, 500.0, 1.0, 400.0, 300.0);
        // Al centro della mappa: scorrimento 500-200=300, 250-150=100.
        let (sx, sy) = m.scroll_for_fraction(0.5, 0.5, 400.0, 300.0);
        assert!((sx - 300.0).abs() < 1e-4 && (sy - 100.0).abs() < 1e-4);
        // Angoli: limitato a inizio/fine.
        assert_eq!(m.scroll_for_fraction(0.0, 0.0, 400.0, 300.0), (0.0, 0.0));
        assert_eq!(m.scroll_for_fraction(1.0, 1.0, 400.0, 300.0), (600.0, 200.0));
        // Fuori 0..1: limitato.
        assert_eq!(m.scroll_for_fraction(-2.0, 3.0, 400.0, 300.0), (0.0, 200.0));
        // Immagine che sta tutta nell'area: nessuno scorrimento.
        let s = Metrics::new(100.0, 50.0, 1.0, 400.0, 300.0);
        assert_eq!(s.scroll_for_fraction(0.8, 0.9, 400.0, 300.0), (0.0, 0.0));
        // Stessa cosa dalla funzione pubblica e dal punto sulla mappa.
        assert_eq!(scroll_for_minimap(0.5, 0.5, 1000.0, 500.0, 1.0, 400.0, 300.0), (300.0, 100.0));
        let map = Rect::new(10.0, 20.0, 200.0, 100.0);
        let (mx, my) = scroll_for_minimap_at(map, 110.0, 70.0, 1000.0, 500.0, 1.0, 400.0, 300.0);
        assert!((mx - 300.0).abs() < 1e-4 && (my - 100.0).abs() < 1e-4);
        // Mappa degenere: nessuno scorrimento.
        assert_eq!(scroll_for_minimap_at(Rect::new(0.0, 0.0, 0.0, 10.0), 5.0, 5.0, 1000.0, 500.0, 1.0, 400.0, 300.0), (0.0, 0.0));
    }

    #[test]
    fn stato_adattato_all_apertura_e_dopo_ctrl_zero() {
        let mut st = State::new();
        assert!(st.is_fit());
        assert_eq!(st.zoom(), 1.0);
        // Finché immagine e area non sono note non cambia nulla.
        assert!(!st.sync_fit(0.0, 0.0, 400.0, 300.0, 24.0));
        // Primo calcolo: adattata all'area (448 riduce a 400 → 0.5).
        assert!(st.sync_fit(800.0, 600.0, 448.0, 348.0, 24.0));
        assert!((st.zoom() - 0.5).abs() < 1e-4);
        // Stesse dimensioni: nessun ricalcolo.
        assert!(!st.sync_fit(800.0, 600.0, 448.0, 348.0, 24.0));
        // Area cambiata: si riadatta.
        assert!(st.sync_fit(800.0, 600.0, 204.0, 104.0, 24.0));
        assert_eq!(st.zoom(), MIN_ZOOM);
        // Zoom esplicito: esce dall'adattamento, anche se l'area cambia.
        st.set_zoom(2.0);
        assert!(!st.is_fit());
        assert!(!st.sync_fit(800.0, 600.0, 4000.0, 3000.0, 24.0));
        assert_eq!(st.zoom(), 2.0);
        // Ctrl+0: riadatta e azzera lo scorrimento.
        st.set_scroll(50.0, 80.0);
        st.request_fit();
        assert!(st.is_fit());
        assert_eq!(st.scroll(), (0.0, 0.0));
        assert!(st.sync_fit(800.0, 600.0, 448.0, 348.0, 24.0));
        assert!((st.zoom() - 0.5).abs() < 1e-4);
    }

    #[test]
    fn scatti_di_zoom_limitati() {
        let mut st = State::new();
        st.set_zoom(1.0);
        assert!((st.zoom_in() - ZOOM_STEP).abs() < 1e-5);
        assert!((st.zoom_out() - 1.0).abs() < 1e-5);
        st.set_zoom(MAX_ZOOM);
        assert_eq!(st.zoom_in(), MAX_ZOOM);
        st.set_zoom(MIN_ZOOM);
        assert_eq!(st.zoom_out(), MIN_ZOOM);
    }

    #[test]
    fn scorrimento_limitato_dal_modello() {
        let m = Metrics::new(1000.0, 500.0, 1.0, 400.0, 300.0);
        let mut st = State::new();
        st.set_zoom(1.0);
        st.scroll_by(5000.0, 5000.0, &m);
        assert_eq!(st.scroll(), (600.0, 200.0));
        st.scroll_by(-10000.0, -10000.0, &m);
        assert_eq!(st.scroll(), (0.0, 0.0));
        st.set_scroll(f32::MAX, f32::MIN);
        st.clamp(&m);
        assert_eq!(st.scroll(), (600.0, 0.0));
        // Immagine dentro l'area: non ci si sposta.
        let fits = Metrics::new(100.0, 50.0, 1.0, 400.0, 300.0);
        st.scroll_by(100.0, 100.0, &fits);
        assert_eq!(st.scroll(), (0.0, 0.0));
    }

    #[test]
    fn zoom_attorno_a_un_punto() {
        let mut st = State::new();
        st.set_zoom(1.0);
        // Immagine 800×600 in area 400×300, in cima a sinistra.
        // Il punto (100, 50) è al 12.5% × 50% dell'immagine; a 200% deve restare lì.
        let z = st.zoom_at(2.0, 100.0, 50.0, 800.0, 600.0, 400.0, 300.0);
        assert!((z - 2.0).abs() < 1e-5);
        let (sx, sy) = st.scroll();
        assert!((sx - 100.0).abs() < 1e-3 && (sy - 50.0).abs() < 1e-3);
        assert!(!st.is_fit());
        // Il punto dell'immagine era (100, 50) a schermo: dopo lo zoom cade ancora a (100, 50).
        let m = Metrics::new(800.0, 600.0, st.zoom(), 400.0, 300.0);
        let (ox, oy) = m.origin(400.0, 300.0, sx, sy);
        assert!((ox + 0.125 * m.width - 100.0).abs() < 1e-3);
        assert!((oy + (50.0 / 600.0) * m.height - 50.0).abs() < 1e-3);
    }

    #[test]
    fn cursore_zoom_logaritmico_e_estremi() {
        // Estremi della traccia: 10% a sinistra, 800% a destra.
        assert_eq!(zoom_to_fraction(MIN_ZOOM), 0.0);
        assert!((zoom_to_fraction(MAX_ZOOM) - 1.0).abs() < 1e-5);
        assert!((fraction_to_zoom(0.0) - MIN_ZOOM).abs() < 1e-6);
        assert!((fraction_to_zoom(1.0) - MAX_ZOOM).abs() < 1e-4);
        // Andata e ritorno: valore → posizione → valore.
        for z in [0.1, 0.25, 0.5, 1.0, 1.5, 2.0, 4.0, 8.0] {
            let f = zoom_to_fraction(z);
            let back = fraction_to_zoom(f);
            assert!((back - z).abs() < 1e-4, "zoom {z} → {f} → {back}");
        }
        // Il 100% sta oltre la metà (scala logaritmica), non al centro.
        let f100 = zoom_to_fraction(1.0);
        assert!(f100 > 0.5 && f100 < 0.6);
        // Fuori dagli estremi: limitato a 10%/800%; frazioni non finite → 10%.
        assert!((fraction_to_zoom(-3.0) - MIN_ZOOM).abs() < 1e-6);
        assert!((fraction_to_zoom(9.0) - MAX_ZOOM).abs() < 1e-4);
        assert_eq!(fraction_to_zoom(f32::NAN), MIN_ZOOM);
        assert_eq!(zoom_to_fraction(f32::NAN), zoom_to_fraction(1.0));
    }

    #[test]
    fn click_sulla_traccia_dello_zoom() {
        // Traccia da x=100 a x=300 (200 DIP): il centro vale il 100% della scala logaritmica,
        // cioè sqrt(0.1 * 8) ≈ 0.894.
        let x = 100.0;
        let w = 200.0;
        let mid = slider_zoom_at(100.0 + w / 2.0, x, w);
        assert!((mid - (MIN_ZOOM * MAX_ZOOM).sqrt()).abs() < 1e-4);
        // Estremi e fuori traccia: il click a sinistra è 10%, a destra 800%.
        assert!((slider_zoom_at(x, x, w) - MIN_ZOOM).abs() < 1e-6);
        assert!((slider_zoom_at(x + w, x, w) - MAX_ZOOM).abs() < 1e-4);
        assert!((slider_zoom_at(x - 50.0, x, w) - MIN_ZOOM).abs() < 1e-6);
        assert!((slider_zoom_at(x + w + 50.0, x, w) - MAX_ZOOM).abs() < 1e-4);
        // Il pollice in quella posizione riporta lo stesso zoom.
        let t = slider_thumb_x(mid, x, w);
        assert!((t - (x + w / 2.0)).abs() < 1e-3);
        // Traccia degenere: 100%.
        assert_eq!(slider_zoom_at(x, x, 0.0), 1.0);
        assert_eq!(slider_zoom_at(f32::NAN, x, w), 1.0);
    }

    #[test]
    fn zoom_to_mantiene_il_punto_e_non_tocca_l_adattamento_se_non_cambia() {
        let mut st = State::new();
        st.sync_fit(800.0, 600.0, 448.0, 348.0, 24.0);
        assert!((st.zoom() - 0.5).abs() < 1e-4);
        // Stesso valore: resta in adattamento.
        let z = st.zoom_to(st.zoom(), 200.0, 150.0, 800.0, 600.0, 400.0, 300.0);
        assert_eq!(z, st.zoom());
        assert!(st.is_fit());
        // Nuovo valore attorno al punto (100, 50) in area 400×300.
        let old = Metrics::new(800.0, 600.0, st.zoom(), 400.0, 300.0);
        let (ox, oy) = old.origin(400.0, 300.0, st.scroll().0, st.scroll().1);
        let fx = (100.0 - ox) / old.width;
        let fy = (50.0 - oy) / old.height;
        let z = st.zoom_to(2.0, 100.0, 50.0, 800.0, 600.0, 400.0, 300.0);
        assert!((z - 2.0).abs() < 1e-5);
        assert!(!st.is_fit());
        let new = Metrics::new(800.0, 600.0, st.zoom(), 400.0, 300.0);
        let (nx, ny) = new.origin(400.0, 300.0, st.scroll().0, st.scroll().1);
        assert!((nx + fx * new.width - 100.0).abs() < 1e-2);
        assert!((ny + fy * new.height - 50.0).abs() < 1e-2);
        // Oltre gli estremi: limitato.
        assert_eq!(st.zoom_to(100.0, 100.0, 50.0, 800.0, 600.0, 400.0, 300.0), MAX_ZOOM);
        assert_eq!(st.zoom_to(0.001, 100.0, 50.0, 800.0, 600.0, 400.0, 300.0), MIN_ZOOM);
    }

    #[test]
    fn minimappa_in_basso_a_destra_con_o_senza_scrollbar() {
        let body = Rect::new(0.0, 0.0, 600.0, 400.0);
        // 1000×500: scala 160/1000 = 0.16 → 160×80 (proporzioni rispettate), in basso a destra.
        let no_bars = minimap_frame(body, 1000.0, 500.0, false, false).unwrap();
        assert!((no_bars.w - 160.0).abs() < 1e-4 && (no_bars.h - 80.0).abs() < 1e-4);
        assert!((no_bars.x - (600.0 - MINIMAP_MARGIN - 160.0)).abs() < 1e-4);
        assert!((no_bars.y - (400.0 - MINIMAP_MARGIN - 80.0)).abs() < 1e-4);
        // Scrollbar verticale/orizzontale: la minimappa si sposta sopra/sinistra della striscia.
        let v = minimap_frame(body, 1000.0, 500.0, true, false).unwrap();
        assert!((v.x - (no_bars.x - SCROLLBAR_BAND)).abs() < 1e-4);
        assert!((v.y - no_bars.y).abs() < 1e-4);
        let h = minimap_frame(body, 1000.0, 500.0, false, true).unwrap();
        assert!((h.x - no_bars.x).abs() < 1e-4);
        assert!((h.y - (no_bars.y - SCROLLBAR_BAND)).abs() < 1e-4);
        let both = minimap_frame(body, 1000.0, 500.0, true, true).unwrap();
        assert!(both.x + both.w <= body.x + body.w - MINIMAP_MARGIN - SCROLLBAR_BAND + 1e-4);
        assert!(both.y + both.h <= body.y + body.h - MINIMAP_MARGIN - SCROLLBAR_BAND + 1e-4);
        // Vertice in basso a destra del corpo traslato.
        let shifted = minimap_frame(Rect::new(10.0, 20.0, 600.0, 400.0), 1000.0, 500.0, false, false).unwrap();
        assert!((shifted.x - (no_bars.x + 10.0)).abs() < 1e-4);
        assert!((shifted.y - (no_bars.y + 20.0)).abs() < 1e-4);
    }

    #[test]
    fn minimappa_rispetta_proporzioni_massimo_e_corpo_piccolo() {
        // Verticale: il lato limitante è l'altezza massima 120.
        let portrait = minimap_frame(Rect::new(0.0, 0.0, 600.0, 400.0), 500.0, 1000.0, false, false).unwrap();
        assert!((portrait.h - MINIMAP_MAX_H).abs() < 1e-4);
        assert!((portrait.w - 60.0).abs() < 1e-4);
        // Quadrata: 120×120, non 160×160.
        let square = minimap_frame(Rect::new(0.0, 0.0, 600.0, 400.0), 1000.0, 1000.0, false, false).unwrap();
        assert!((square.w - 120.0).abs() < 1e-4 && (square.h - 120.0).abs() < 1e-4);
        // Corpo piccolo: la minimappa si restringe per starci con il margine.
        let small = minimap_frame(Rect::new(0.0, 0.0, 100.0, 100.0), 1000.0, 500.0, false, false).unwrap();
        assert!((small.w - 80.0).abs() < 1e-4 && (small.h - 40.0).abs() < 1e-4);
        assert!((small.x - 10.0).abs() < 1e-4 && (small.y - 50.0).abs() < 1e-4);
        // Corpo troppo piccolo per margine e minimappa, o dati non validi: nessuna minimappa.
        assert!(minimap_frame(Rect::new(0.0, 0.0, 15.0, 15.0), 1000.0, 500.0, false, false).is_none());
        assert!(minimap_frame(Rect::new(0.0, 0.0, 0.0, 400.0), 1000.0, 500.0, false, false).is_none());
        assert!(minimap_frame(Rect::new(0.0, 0.0, 600.0, 400.0), 0.0, 500.0, false, false).is_none());
        assert!(minimap_frame(Rect::new(0.0, 0.0, 600.0, 400.0), f32::NAN, 500.0, false, false).is_none());
    }

    #[test]
    fn riquadro_della_vista_dentro_la_minimappa() {
        let m = Metrics::new(1000.0, 500.0, 1.0, 400.0, 300.0);
        assert!(m.scrollable());
        let map = Rect::new(400.0, 250.0, 160.0, 80.0);
        // In cima a sinistra: 400/1000 = 40% della mappa in larghezza, 300/500 = 60% in altezza.
        let vp = m.minimap_viewport(map, 400.0, 300.0, 0.0, 0.0);
        assert!((vp.x - map.x).abs() < 1e-4 && (vp.y - map.y).abs() < 1e-4);
        assert!((vp.w - 64.0).abs() < 1e-4 && (vp.h - 48.0).abs() < 1e-4);
        // In fondo a destra: il riquadro tocca il bordo della mappa senza uscirne.
        let end = m.minimap_viewport(map, 400.0, 300.0, 9999.0, 9999.0);
        assert!((end.x + end.w - (map.x + map.w)).abs() < 1e-3);
        assert!((end.y + end.h - (map.y + map.h)).abs() < 1e-3);
        assert!(end.x >= map.x && end.y >= map.y);
        // A metà scorrimento il riquadro è centrato a metà mappa.
        let half = m.minimap_viewport(map, 400.0, 300.0, 300.0, 100.0);
        assert!((half.x + half.w / 2.0 - map.cx()).abs() < 1e-3);
        assert!((half.y + half.h / 2.0 - map.cy()).abs() < 1e-3);
        // Immagine che sta tutta: non scorre, il riquadro è l'intera mappa.
        let fits = Metrics::new(100.0, 50.0, 1.0, 400.0, 300.0);
        assert!(!fits.scrollable());
        let full = fits.minimap_viewport(map, 400.0, 300.0, 0.0, 0.0);
        assert!((full.x - map.x).abs() < 1e-4 && (full.w - map.w).abs() < 1e-4);
        // Mappa degenere: riquadro vuoto.
        let empty = m.minimap_viewport(Rect::new(10.0, 20.0, 0.0, 80.0), 400.0, 300.0, 0.0, 0.0);
        assert_eq!(empty, Rect::new(10.0, 20.0, 0.0, 0.0));
    }

    #[test]
    fn punto_della_minimappa_fuori_dai_bordi_si_limita() {
        let m = Metrics::new(1000.0, 500.0, 1.0, 400.0, 300.0);
        let map = Rect::new(400.0, 250.0, 160.0, 80.0);
        // Sopra a sinistra della mappa → inizio dell'immagine.
        assert_eq!(scroll_for_minimap_at(map, 0.0, 0.0, 1000.0, 500.0, 1.0, 400.0, 300.0), (0.0, 0.0));
        // Sotto a destra → fondo dell'immagine (600, 200).
        let (sx, sy) = scroll_for_minimap_at(map, 9999.0, 9999.0, 1000.0, 500.0, 1.0, 400.0, 300.0);
        assert!((sx - 600.0).abs() < 1e-4 && (sy - 200.0).abs() < 1e-4);
        // Un punto interno centra la vista lì.
        let (cx, cy) = scroll_for_minimap_at(map, map.cx(), map.cy(), 1000.0, 500.0, 1.0, 400.0, 300.0);
        assert!((cx - 300.0).abs() < 1e-4 && (cy - 100.0).abs() < 1e-4);
        // Oltre il bordo senza superare i limiti di scorrimento del modello.
        assert!(cx <= m.max_scroll_x && cy <= m.max_scroll_y);
    }
}
