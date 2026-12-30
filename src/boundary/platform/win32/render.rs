//! Direct2D + DirectWrite: render target sulla finestra, formati di testo e metriche cella.

use crate::entity::term::pane::{CursorShape, FLAG_BOLD, FLAG_FAINT, FLAG_ITALIC, FLAG_STRIKE, FLAG_UNDERLINE, VtPane};
use libghostty_vt::unicode::codepoint_width;
use super::window::Window;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, ID2D1Bitmap};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_GLYPH_RUN,
    DWRITE_LINE_METRICS, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteFont1, IDWriteFontCollection, IDWriteFontFace, IDWriteTextFormat,
    IDWriteTextLayout,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{HSTRING, Result};

pub use crate::entity::geom::{Color, Raster, hex, rgb};

// Primitive dei controlli dei pannelli (#100): contorno arrotondato, testo a dimensione e peso
// dati, glifi di Segoe Fluent Icons.
#[path = "render_ui.rs"]
mod ui_ext;

fn d2d(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

/// Carattere con cui disegnare un testo semplice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Font dell'interfaccia (Segoe UI 9 pt).
    Ui,
    /// Font monospazio del terminale, nello stile indicato (usato dai test di disegno: la UI
    /// passa da `Draw::text_pt` o `Renderer::text_layout`).
    #[cfg_attr(not(test), allow(dead_code))]
    Mono { bold: bool, italic: bool },
}

/// Testo impaginato con `Renderer::text_layout`, da disegnare con `Draw::layout`.
pub struct TextLayout(IDWriteTextLayout);

/// Render target di una finestra secondaria (documento staccato), con pennello e bitmap sue.
#[derive(Default)]
struct Surface {
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    bitmaps: HashMap<usize, (Weak<Raster>, ID2D1Bitmap)>,
}

pub struct Renderer {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    /// regular, bold, italic, bold+italic
    formats: [IDWriteTextFormat; 4],
    /// Glifi dei quattro stili per il terminale.
    glyphs: [Glyphs; 4],
    ui_format: IDWriteTextFormat,
    /// Scala delle icone dell'interfaccia (1.0 = grandezza normale): glifi di `Draw::glyph` e
    /// icone vettoriali dei programmi.
    icon_scale: f32,
    /// Font dell'interfaccia scalato di `explorer_scale`: testo di albero, git, agenti e sessioni.
    explorer_format: IDWriteTextFormat,
    /// Scala del testo degli explorer (1.0 = grandezza normale).
    explorer_scale: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    /// Distanza della linea di base dal bordo alto della cella, in DIP.
    baseline: f32,
    pub dpi: f32,
    font_family: String,
    /// Famiglia effettivamente usata (quella richiesta se installata, altrimenti Consolas):
    /// anche i formati a dimensione arbitraria devono usare questa, o DirectWrite ripiega su
    /// un font proporzionale e i caratteri si sovrappongono.
    resolved_family: String,
    font_size_pt: f32,
    /// Inizio dell'ultimo frame (l'app ne regola il ritmo dei ridisegni dovuti all'output).
    last_frame: Option<Instant>,
    /// Bitmap Direct2D delle immagini già disegnate (chiave: indirizzo del `Raster` condiviso).
    /// Legate al render target: si svuota quando il target viene ricreato.
    bitmaps: RefCell<HashMap<usize, (Weak<Raster>, ID2D1Bitmap)>>,
    /// Formati del font monospazio a dimensione arbitraria (anteprima Markdown, chiave:
    /// pt in quarti di punto + stile), indipendenti dalla dimensione del terminale.
    pt_formats: RefCell<HashMap<(u32, u8), IDWriteTextFormat>>,
    /// Formati dell'interfaccia a dimensione e peso dati, centrati in verticale (chiave: DIP in
    /// quarti, peso, font delle icone): intestazioni dei pane, glifi di Segoe Fluent Icons.
    styled_formats: RefCell<HashMap<(u32, i32), IDWriteTextFormat>>,
    /// Micro-animazioni (#104): vero se «Effetti di animazione» di Windows è acceso.
    anim_enabled: std::cell::Cell<bool>,
    /// Alfa attuali degli sfondi sotto il mouse (chiave: riquadro in quarti di DIP).
    hover_alphas: RefCell<HashMap<crate::entity::anim::ItemKey, f32>>,
    /// Riquadri sotto il mouse visti nell'ultimo frame (`Draw::fill_hover`).
    hover_seen: RefCell<Vec<crate::entity::anim::ItemKey>>,
    /// Finestra del render target qui sopra (la principale: la prima disegnata).
    main: Option<isize>,
    /// Render target delle finestre secondarie, per maniglia: in `frame` si scambiano con quelli
    /// qui sopra, così disegno e cache delle bitmap restano gli stessi.
    others: HashMap<isize, Surface>,
}

/// Faccia del font monospazio di uno stile, con la cache carattere → glifo. I glifi del
/// terminale si disegnano con avanzamento fisso pari a `cell_w`, così ogni carattere cade
/// esattamente sulla sua cella: DrawText userebbe l'avanzamento naturale (frazionario) e su
/// una riga lunga il testo scivolerebbe rispetto alla griglia e al cursore.
struct Glyphs {
    /// `None` = font non trovato: si disegna solo con DrawText.
    face: Option<IDWriteFontFace>,
    /// Dimensione del font in DIP.
    em: f32,
    ascii: [u16; 128],
    /// Altri caratteri già cercati (0 = assente nel font: si passa a DrawText, con fallback).
    other: RefCell<HashMap<char, u16>>,
}

impl Glyphs {
    fn new(dw: &IDWriteFactory, family: &str, weight: DWRITE_FONT_WEIGHT, style: DWRITE_FONT_STYLE, em: f32) -> Self {
        let face = font_face(dw, family, weight, style);
        let mut ascii = [0u16; 128];
        if let Some(f) = &face {
            let cps: Vec<u32> = (0..128).collect();
            // SAFETY: entrambi i buffer hanno 128 elementi, come il conteggio passato.
            if unsafe { f.GetGlyphIndices(cps.as_ptr(), 128, ascii.as_mut_ptr()) }.is_err() {
                ascii = [0; 128];
            }
        }
        Self { face, em, ascii, other: RefCell::default() }
    }

    /// Glifo di `c` nel font (0 = assente).
    fn get(&self, c: char) -> u16 {
        if (c as u32) < 128 {
            return self.ascii[c as usize];
        }
        let Some(face) = &self.face else { return 0 };
        *self.other.borrow_mut().entry(c).or_insert_with(|| {
            let cp = c as u32;
            let mut g = 0u16;
            // SAFETY: un codepoint in ingresso, un glifo in uscita.
            let _ = unsafe { face.GetGlyphIndices(&cp, 1, &mut g) };
            g
        })
    }
}

/// Faccia del font `family` installato, con peso e stile richiesti (simulati se mancano).
fn font_face(dw: &IDWriteFactory, family: &str, weight: DWRITE_FONT_WEIGHT, style: DWRITE_FONT_STYLE) -> Option<IDWriteFontFace> {
    unsafe {
        let mut coll: Option<IDWriteFontCollection> = None;
        dw.GetSystemFontCollection(&mut coll, false).ok()?;
        let coll = coll?;
        let (mut idx, mut exists) = (0u32, windows::core::BOOL(0));
        coll.FindFamilyName(&HSTRING::from(family), &mut idx, &mut exists).ok()?;
        if !exists.as_bool() {
            return None;
        }
        let font = coll.GetFontFamily(idx).ok()?.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, style).ok()?;
        font.CreateFontFace().ok()
    }
}

/// Famiglia effettiva del terminale: quella richiesta se è installata, altrimenti Consolas
/// (così metriche delle celle e glifi vengono dallo stesso font).
fn effective_family(dw: &IDWriteFactory, family: &str) -> String {
    if font_face(dw, family, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL).is_some() {
        family.to_string()
    } else {
        "Consolas".to_string()
    }
}

fn make_glyphs(dw: &IDWriteFactory, family: &str, pt: f32) -> [Glyphs; 4] {
    let em = pt * 96.0 / 72.0;
    [
        Glyphs::new(dw, family, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, em),
        Glyphs::new(dw, family, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL, em),
        Glyphs::new(dw, family, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_ITALIC, em),
        Glyphs::new(dw, family, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_ITALIC, em),
    ]
}

impl Renderer {
    pub fn new(dpi: f32, font_family: &str, font_size_pt: f32) -> Result<Self> {
        let factory: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let family = effective_family(&dwrite, font_family);
        let (formats, ui_format) = make_formats(&dwrite, &family, font_size_pt)?;
        let glyphs = make_glyphs(&dwrite, &family, font_size_pt);
        let mut r = Self {
            factory,
            dwrite,
            target: None,
            brush: None,
            formats,
            glyphs,
            explorer_format: ui_format.clone(),
            explorer_scale: 1.0,
            ui_format,
            icon_scale: 1.0,
            cell_w: 8.0,
            cell_h: 16.0,
            baseline: 12.0,
            dpi,
            font_family: font_family.to_string(),
            resolved_family: family.clone(),
            font_size_pt,
            last_frame: None,
            bitmaps: RefCell::default(),
            pt_formats: RefCell::default(),
            styled_formats: RefCell::default(),
            anim_enabled: std::cell::Cell::new(true),
            hover_alphas: RefCell::default(),
            hover_seen: RefCell::default(),
            main: None,
            others: HashMap::new(),
        };
        r.measure()?;
        Ok(r)
    }

    /// Le dimensioni sono in DIP (1/96 di pollice); Direct2D scala con il DPI del target.
    fn measure(&mut self) -> Result<()> {
        let text: Vec<u16> = "MMMMMMMMMM".encode_utf16().collect();
        let layout = unsafe { self.dwrite.CreateTextLayout(&text, &self.formats[0], 1000.0, 1000.0)? };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut m)? };
        let mut line = [DWRITE_LINE_METRICS::default()];
        let mut lines = 0u32;
        unsafe { layout.GetLineMetrics(Some(&mut line), &mut lines)? };
        // Allinea a pixel fisici per evitare sbavature fra celle.
        let px = self.dpi / 96.0;
        self.cell_w = ((m.widthIncludingTrailingWhitespace / 10.0) * px).round().max(1.0) / px;
        self.cell_h = (m.height * px).ceil().max(1.0) / px;
        self.baseline = if lines > 0 { line[0].baseline } else { m.height * 0.8 };
        Ok(())
    }

    pub fn set_dpi(&mut self, dpi: f32) -> Result<()> {
        self.dpi = dpi;
        if let Some(t) = &self.target {
            unsafe { t.SetDpi(dpi, dpi) };
        }
        // Le finestre secondarie usano lo stesso DPI della principale.
        for t in self.others.values().filter_map(|s| s.target.as_ref()) {
            unsafe { t.SetDpi(dpi, dpi) };
        }
        self.measure()
    }

    pub fn set_font_size(&mut self, pt: f32) -> Result<()> {
        self.font_size_pt = pt.clamp(6.0, 48.0);
        let family = effective_family(&self.dwrite, &self.font_family);
        let (formats, ui) = make_formats(&self.dwrite, &family, self.font_size_pt)?;
        self.formats = formats;
        self.ui_format = ui;
        self.glyphs = make_glyphs(&self.dwrite, &family, self.font_size_pt);
        self.resolved_family = family;
        self.pt_formats.borrow_mut().clear();
        self.measure()
    }

    pub fn font_size(&self) -> f32 {
        self.font_size_pt
    }

    /// Scala delle icone dell'interfaccia: glifi disegnati con `Draw::glyph` e icone vettoriali
    /// dei programmi (src/boundary/ui/icons.rs, la scala la applica chi le disegna).
    pub fn set_icon_scale(&mut self, k: f32) {
        self.icon_scale = if k.is_finite() { k.clamp(0.5, 2.0) } else { 1.0 };
    }

    pub fn icon_scale(&self) -> f32 {
        self.icon_scale
    }

    /// Scala del testo degli explorer (impostazione «Testo degli explorer»): formato usato da
    /// `Draw::etext` e `Renderer::etext_width`.
    pub fn set_explorer_scale(&mut self, k: f32) {
        let k = if k.is_finite() { k.clamp(0.5, 2.0) } else { 1.0 };
        if let Ok(f) = ui_format_scaled(&self.dwrite, k) {
            self.explorer_format = f;
            self.explorer_scale = k;
        }
    }

    pub fn explorer_scale(&self) -> f32 {
        self.explorer_scale
    }

    /// Larghezza in DIP di `text` nel font degli explorer.
    pub fn etext_width(&self, text: &str) -> f32 {
        self.width_with(text, &self.explorer_format)
    }

    /// Formato monospazio del terminale (editor di file e blocchi di codice).
    fn mono_format(&self, bold: bool, italic: bool) -> IDWriteTextFormat {
        self.formats[bold as usize | ((italic as usize) << 1)].clone()
    }

    /// Formato del font monospazio a `pt` punti, in cache: il testo dell'anteprima non dipende
    /// dalla dimensione del terminale.
    pub fn mono_format_pt(&self, pt: f32, bold: bool, italic: bool) -> IDWriteTextFormat {
        let key = ((pt * 4.0).round().max(1.0) as u32, bold as u8 | ((italic as u8) << 1));
        let mut cache = self.pt_formats.borrow_mut();
        if let Some(f) = cache.get(&key) {
            return f.clone();
        }
        let fam = HSTRING::from(self.resolved_family.as_str());
        let locale = HSTRING::from("en-us");
        let weight = if bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
        let style = if italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
        let f = unsafe {
            self.dwrite
                .CreateTextFormat(&fam, None, weight, style, DWRITE_FONT_STRETCH_NORMAL, pt.max(1.0) * 96.0 / 72.0, &locale)
                .unwrap_or_else(|_| self.formats[bold as usize | ((italic as usize) << 1)].clone())
        };
        cache.insert(key, f.clone());
        f
    }

    /// Avanzamento e altezza di riga del font monospazio a `pt` punti (DIP).
    pub fn mono_metrics_pt(&self, pt: f32) -> (f32, f32) {
        let format = self.mono_format_pt(pt, false, false);
        let wide: Vec<u16> = "M".encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &format, 1000.0, 1000.0) else {
                return (pt * 96.0 / 72.0 * 0.6, pt * 96.0 / 72.0 * 1.2);
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_err() {
                return (pt * 96.0 / 72.0 * 0.6, pt * 96.0 / 72.0 * 1.2);
            }
            (m.widthIncludingTrailingWhitespace, m.height)
        }
    }

    /// Formato Segoe UI a `size` DIP e peso `weight` (400 normale, 600 Semibold), centrato in
    /// verticale nel riquadro, in cache. `None` se DirectWrite non lo crea. I glifi delle icone
    /// hanno il loro formato in `render_ui.rs` (`Draw::glyph`).
    fn styled_format(&self, size: f32, weight: i32) -> Option<IDWriteTextFormat> {
        use windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_CENTER;
        let key = ((size * 4.0).round().max(1.0) as u32, weight);
        if let Some(f) = self.styled_formats.borrow().get(&key) {
            return Some(f.clone());
        }
        let f = unsafe {
            let f = self
                .dwrite
                .CreateTextFormat(&HSTRING::from(ui_ext::ui_family(&self.dwrite)), None, DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size.max(1.0), &HSTRING::from("en-us"))
                .ok()?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER).ok()?;
            f
        };
        self.styled_formats.borrow_mut().insert(key, f.clone());
        Some(f)
    }

    /// Larghezza in DIP di `text` in Segoe UI a `size` DIP (`semibold` = peso 600).
    pub fn ui_text_width_sized(&self, text: &str, size: f32, semibold: bool) -> f32 {
        match self.styled_format(size, if semibold { 600 } else { 400 }) {
            Some(f) => self.width_with(text, &f),
            None => self.ui_text_width(text),
        }
    }

    pub fn font_family(&self) -> &str {
        &self.font_family
    }

    pub fn set_font_family(&mut self, family: &str) -> Result<()> {
        self.font_family = family.to_string();
        self.set_font_size(self.font_size_pt)
    }

    /// Famiglie di font monospace installate (per le impostazioni).
    pub fn monospace_fonts(&self) -> Vec<String> {
        let mut out = Vec::new();
        unsafe {
            let mut coll: Option<IDWriteFontCollection> = None;
            if self.dwrite.GetSystemFontCollection(&mut coll, false).is_err() {
                return out;
            }
            let Some(coll) = coll else { return out };
            for i in 0..coll.GetFontFamilyCount() {
                let Ok(fam) = coll.GetFontFamily(i) else { continue };
                let Ok(font) = fam.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)
                else {
                    continue;
                };
                let Ok(f1) = font.cast::<IDWriteFont1>() else { continue };
                if !f1.IsMonospacedFont().as_bool() {
                    continue;
                }
                let Ok(names) = fam.GetFamilyNames() else { continue };
                let mut idx = 0u32;
                let mut exists = windows::core::BOOL(0);
                let _ = names.FindLocaleName(windows::core::w!("en-us"), &mut idx, &mut exists);
                if !exists.as_bool() {
                    idx = 0;
                }
                let len = names.GetStringLength(idx).unwrap_or(0) as usize;
                let mut buf = vec![0u16; len + 1];
                if names.GetString(idx, &mut buf).is_ok() {
                    out.push(String::from_utf16_lossy(&buf[..len]));
                }
            }
        }
        out.sort_by_key(|s| s.to_lowercase());
        out.dedup();
        out
    }

    fn ensure_target(&mut self, hwnd: HWND) -> Result<()> {
        if self.target.is_some() {
            return Ok(());
        }
        let mut rc = RECT::default();
        unsafe { GetClientRect(hwnd, &mut rc)? };
        let props = D2D1_RENDER_TARGET_PROPERTIES { dpiX: self.dpi, dpiY: self.dpi, ..Default::default() };
        let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width: (rc.right - rc.left) as u32, height: (rc.bottom - rc.top) as u32 },
            // EndDraw non aspetta il vblank: il compositore (DWM) evita comunque lo strappo e
            // il thread UI non resta fermo fino a un frame intero dopo ogni disegno, mentre
            // tastiera e output aspettano. Il ritmo dei frame lo limita l'app (WM_PTY).
            presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
        };
        let target = unsafe { self.factory.CreateHwndRenderTarget(&props, &hprops)? };
        self.bitmaps.borrow_mut().clear();
        let brush = unsafe { target.CreateSolidColorBrush(&d2d(hex(0xffffff)), None)? };
        self.target = Some(target);
        self.brush = Some(brush);
        Ok(())
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if let Some(t) = &self.target {
            let _ = unsafe { t.Resize(&D2D_SIZE_U { width: w, height: h }) };
        }
    }

    /// Area client in DIP.
    /// Dimensione dell'area client della finestra in DIP.
    pub fn client_dip(&self, win: Window) -> (f32, f32) {
        let (w, h) = win.client_size();
        let s = 96.0 / self.dpi;
        (w as f32 * s, h as f32 * s)
    }

    /// Prepara il frame delle micro-animazioni: se sono accese, gli sfondi sotto il mouse
    /// disegnati con [`Draw::fill_hover`] prendono l'alfa della loro traccia; se sono spente il
    /// disegno salta direttamente al fotogramma finale.
    pub fn set_anim_hover(&mut self, enabled: bool, alphas: impl IntoIterator<Item = (crate::entity::anim::ItemKey, f32)>) {
        self.anim_enabled.set(enabled);
        let mut map = self.hover_alphas.borrow_mut();
        map.clear();
        if enabled {
            map.extend(alphas);
        }
        self.hover_seen.borrow_mut().clear();
    }

    /// «Effetti di animazione» come all'ultimo [`Self::set_anim_hover`].
    pub fn animations_enabled(&self) -> bool {
        self.anim_enabled.get()
    }

    /// Riquadri che hanno disegnato il proprio hover nell'ultimo frame.
    pub fn take_hover_seen(&self) -> Vec<crate::entity::anim::ItemKey> {
        std::mem::take(&mut *self.hover_seen.borrow_mut())
    }

    /// Esegue un frame. `draw` riceve un contesto di disegno.
    /// Tempo dall'inizio dell'ultimo frame (`Duration::MAX` se non ce ne sono stati).
    pub fn since_last_frame(&self) -> Duration {
        self.last_frame.map_or(Duration::MAX, |t| t.elapsed())
    }

    pub fn frame(&mut self, win: Window, bg: Color, draw: impl FnOnce(&mut Draw)) -> Result<()> {
        let id = win.id();
        let main = *self.main.get_or_insert(id);
        if id == main {
            return self.frame_here(win, bg, draw);
        }
        // Finestra secondaria: il suo target prende il posto di quello principale per il frame.
        let mut s = self.others.remove(&id).unwrap_or_default();
        self.swap_surface(&mut s);
        let res = self.frame_here(win, bg, draw);
        self.swap_surface(&mut s);
        self.others.insert(id, s);
        res
    }

    fn swap_surface(&mut self, s: &mut Surface) {
        std::mem::swap(&mut self.target, &mut s.target);
        std::mem::swap(&mut self.brush, &mut s.brush);
        std::mem::swap(self.bitmaps.get_mut(), &mut s.bitmaps);
    }

    /// Nuova dimensione dell'area client della finestra `win` (principale o secondaria).
    pub fn resize_window(&mut self, win: Window, w: u32, h: u32) {
        if self.main.is_none_or(|m| m == win.id()) {
            self.resize(w, h);
        } else if let Some(t) = self.others.get(&win.id()).and_then(|s| s.target.as_ref()) {
            let _ = unsafe { t.Resize(&D2D_SIZE_U { width: w, height: h }) };
        }
    }

    /// Libera il render target di una finestra secondaria chiusa.
    pub fn drop_window(&mut self, win: Window) {
        self.others.remove(&win.id());
    }

    fn frame_here(&mut self, win: Window, bg: Color, draw: impl FnOnce(&mut Draw)) -> Result<()> {
        self.last_frame = Some(Instant::now());
        self.ensure_target(win.hwnd())?;
        let target = self.target.clone().unwrap();
        let brush = self.brush.clone().unwrap();
        unsafe {
            target.BeginDraw();
            target.Clear(Some(&d2d(bg)));
        }
        let mut d = Draw::new(&target, &brush, self);
        draw(&mut d);
        let res = unsafe { target.EndDraw(None, None) };
        if res.is_err() {
            // Device perso (driver/GPU reset): ricreato al prossimo frame.
            self.target = None;
            self.brush = None;
            self.bitmaps.borrow_mut().clear();
        }
        Ok(())
    }
}

/// Pixel al massimo in un'immagine decodificata (oltre: errore, per non esaurire la memoria).
const MAX_IMAGE_PIXELS: u64 = 40_000_000;

/// Decodifica un'immagine (PNG, JPEG, GIF: primo fotogramma, BMP, TIFF, ICO, e WebP se il
/// codec è installato) con WIC in pixel BGRA premoltiplicati. Funziona da qualsiasi thread.
pub fn decode_image(bytes: &[u8]) -> std::result::Result<Raster, String> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
        WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
    let err = |e: windows::core::Error| format!("immagine non leggibile ({})", e.message());
    // SAFETY: chiamate COM su oggetti locali a questa funzione; il buffer `bytes` resta valido
    // finché lo stream che lo legge non viene rilasciato (prima del ritorno).
    unsafe {
        // Va bene anche se il thread è già inizializzato (in qualsiasi modalità).
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let stream = wic.CreateStream().map_err(err)?;
        stream.InitializeFromMemory(bytes).map_err(err)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).map_err(err)?;
        let frame = decoder.GetFrame(0).map_err(err)?;
        let conv = wic.CreateFormatConverter().map_err(err)?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)
            .map_err(err)?;
        let (mut w, mut h) = (0u32, 0u32);
        conv.GetSize(&mut w, &mut h).map_err(err)?;
        if w == 0 || h == 0 || w as u64 * h as u64 > MAX_IMAGE_PIXELS {
            return Err(format!("immagine troppo grande o vuota ({w}×{h})"));
        }
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut pixels).map_err(err)?;
        Ok(Raster { w, h, pixels, scale: 1.0 })
    }
}

fn make_formats(dw: &IDWriteFactory, family: &str, pt: f32) -> Result<([IDWriteTextFormat; 4], IDWriteTextFormat)> {
    let size_dip = pt * 96.0 / 72.0;
    let fam = HSTRING::from(family);
    let locale = HSTRING::from("en-us");
    let mk = |weight, style, fam: &HSTRING, size: f32| -> Result<IDWriteTextFormat> {
        let f = unsafe { dw.CreateTextFormat(fam, None, weight, style, DWRITE_FONT_STRETCH_NORMAL, size, &locale)? };
        unsafe { f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
        Ok(f)
    };
    let formats = [
        mk(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, &fam, size_dip)?,
        mk(DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_NORMAL, &fam, size_dip)?,
        mk(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_ITALIC, &fam, size_dip)?,
        mk(DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STYLE_ITALIC, &fam, size_dip)?,
    ];
    let ui = ui_format_scaled(dw, 1.0)?;
    Ok((formats, ui))
}

/// Font dell'interfaccia (corpo `FONT_BODY`) moltiplicato per `k`.
fn ui_format_scaled(dw: &IDWriteFactory, k: f32) -> Result<IDWriteTextFormat> {
    let size = crate::entity::style::FONT_BODY * k;
    let f = unsafe {
        dw.CreateTextFormat(&HSTRING::from(ui_ext::ui_family(dw)), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, &HSTRING::from("en-us"))?
    };
    unsafe { f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)? };
    Ok(f)
}

pub struct Draw<'a> {
    target: &'a ID2D1RenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    pub r: &'a Renderer,
    /// Buffer riusati per i glifi del terminale (indici e avanzamenti).
    glyph_ids: Vec<u16>,
    advances: Vec<f32>,
    /// Moltiplicatore d'alfa del disegno (#104): opacità di popup e modali durante l'apertura.
    opacity: f32,
    /// Scostamento del disegno in DIP (#104): comparsa di popup e modali.
    ox: f32,
    oy: f32,
}

impl<'a> Draw<'a> {
    fn new(target: &'a ID2D1RenderTarget, brush: &'a ID2D1SolidColorBrush, r: &'a Renderer) -> Self {
        Self { target, brush, r, glyph_ids: Vec::new(), advances: Vec::new(), opacity: 1.0, ox: 0.0, oy: 0.0 }
    }

    fn c(&self, c: Color) -> Color {
        Color { a: c.a * self.opacity, ..c }
    }

    fn pt(&self, x: f32, y: f32) -> (f32, f32) {
        (x + self.ox, y + self.oy)
    }

    /// Disegna con l'opacità moltiplicata per `a` (0..=1), senza layer Direct2D: i colori di
    /// riempimento e del testo vengono attenuati dall'alfa. Vale per il testo di popup e modali,
    /// mai per quello del terminale (che si disegna fuori da questi blocchi).
    pub fn with_opacity<T>(&mut self, a: f32, f: impl FnOnce(&mut Self) -> T) -> T {
        let prev = self.opacity;
        self.opacity *= a.clamp(0.0, 1.0);
        let out = f(self);
        self.opacity = prev;
        out
    }

    /// Disegna tutto ciò che fa `f` scostato di (`dx`, `dy`) DIP.
    pub fn with_offset<T>(&mut self, dx: f32, dy: f32, f: impl FnOnce(&mut Self) -> T) -> T {
        let (px, py) = (self.ox, self.oy);
        self.ox += dx;
        self.oy += dy;
        let out = f(self);
        (self.ox, self.oy) = (px, py);
        out
    }

    /// Sfondo sotto il mouse in dissolvenza (#104): riempie il riquadro arrotondato con `color`
    /// all'alfa dell'animazione (`on` = il puntatore è lì in questo frame; `false` disegna la
    /// coda della dissolvenza in uscita finchè l'alfa è > 0). Registra il riquadro fra quelli
    /// visti nell'ultimo frame. Con le animazioni di sistema spente è subito 1 o 0.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_hover(&mut self, on: bool, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color) {
        let key = crate::entity::anim::item_key(crate::entity::geom::Rect::new(x, y, w, h));
        let enabled = self.r.anim_enabled.get();
        let a = if !enabled {
            if on { 1.0 } else { 0.0 }
        } else {
            if on {
                self.r.hover_seen.borrow_mut().push(key);
            }
            self.r.hover_alphas.borrow().get(&key).copied().unwrap_or(0.0)
        };
        if a > 0.004 {
            self.fill_round(x, y, w, h, radius, color.with_alpha(color.a * a));
        }
    }
}

impl Draw<'_> {
    /// Disegna un'immagine nel rettangolo dato (DIP), scalata con interpolazione lineare. La
    /// bitmap Direct2D si crea alla prima volta e resta in cache finché il `Raster` vive.
    pub fn image(&mut self, img: &Arc<Raster>, x: f32, y: f32, w: f32, h: f32, opacity: f32) {
        if img.w == 0 || img.h == 0 || img.pixels.len() < (img.w * img.h * 4) as usize {
            return;
        }
        let key = Arc::as_ptr(img) as usize;
        let mut cache = self.r.bitmaps.borrow_mut();
        cache.retain(|_, (weak, _)| weak.strong_count() > 0);
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.entry(key) {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let size = D2D_SIZE_U { width: img.w, height: img.h };
            // SAFETY: `pixels` contiene almeno `h` righe da `w * 4` byte (controllato sopra).
            let Ok(bmp) = (unsafe { self.target.CreateBitmap(size, Some(img.pixels.as_ptr().cast()), img.w * 4, &props) }) else {
                return;
            };
            slot.insert((Arc::downgrade(img), bmp));
        }
        let Some((_, bmp)) = cache.get(&key) else { return };
        let (x, y) = self.pt(x, y);
        let dest = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        unsafe { self.target.DrawBitmap(bmp, Some(&dest), opacity * self.opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) };
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let (x, y) = self.pt(x, y);
        let c = self.c(c);
        unsafe {
            self.brush.SetColor(&d2d(c));
            self.target.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, self.brush);
        }
    }

    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color, width: f32) {
        let (x, y) = self.pt(x, y);
        let c = self.c(c);
        unsafe {
            self.brush.SetColor(&d2d(c));
            let r = D2D_RECT_F { left: x + width / 2.0, top: y + width / 2.0, right: x + w - width / 2.0, bottom: y + h - width / 2.0 };
            self.target.DrawRectangle(&r, self.brush, width, None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color, font: Font) {
        let format = match font {
            Font::Ui => self.r.ui_format.clone(),
            Font::Mono { bold, italic } => self.r.mono_format(bold, italic),
        };
        self.draw_text(s, x, y, w, h, c, &format);
    }

    /// Testo nel font monospazio a `pt` punti, indipendente dalla dimensione del terminale.
    #[allow(clippy::too_many_arguments)]
    pub fn text_pt(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color, pt: f32, bold: bool, italic: bool) {
        let format = self.r.mono_format_pt(pt, bold, italic);
        self.draw_text(s, x, y, w, h, c, &format);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color, format: &IDWriteTextFormat) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let (x, y) = self.pt(x, y);
        let c = self.c(c);
        unsafe {
            self.brush.SetColor(&d2d(c));
            self.target.DrawText(
                &wide,
                format,
                &D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h },
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn ui_text(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color) {
        self.text(crate::entity::i18n::tr_str(s), x, y, w, h, c, Font::Ui);
    }

    /// Come `ui_text` ma nel font degli explorer (scala «Testo degli explorer»).
    pub fn etext(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let format = self.r.explorer_format.clone();
        self.draw_text(crate::entity::i18n::tr_str(s), x, y, w, h, c, &format);
    }

    /// Scala delle icone dell'interfaccia (impostazione «Icone dell'interfaccia»), per le
    /// icone vettoriali disegnate fuori da [`Draw::glyph`].
    pub fn icon_scale(&self) -> f32 {
        self.r.icon_scale
    }

    pub fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let (x, y) = self.pt(x, y);
        unsafe {
            self.target.PushAxisAlignedClip(
                &D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h },
                D2D1_ANTIALIAS_MODE_ALIASED,
            )
        };
    }

    pub fn pop_clip(&mut self) {
        unsafe { self.target.PopAxisAlignedClip() };
    }

    /// Disegna la griglia di un pane nell'area (x, y).
    pub fn pane(&mut self, p: &VtPane, x: f32, y: f32, w: f32, h: f32, focused: bool) {
        let (cw, ch) = (self.r.cell_w, self.r.cell_h);
        self.push_clip(x, y, w, h);
        self.fill(x, y, w, h, rgb(p.bg));
        // Origine della griglia sui pixel fisici: celle (multipli di pixel), glifi e cursore
        // cadono sugli stessi pixel a ogni DPI.
        let px = self.r.dpi / 96.0;
        let (x, y) = ((x * px).round() / px, (y * px).round() / px);
        self.selection(p, x, y, 1.0);
        for (row, spans) in p.lines.iter().enumerate() {
            let ry = y + row as f32 * ch;
            for s in spans {
                let sx = x + s.col as f32 * cw;
                let sw = s.cols as f32 * cw;
                if let Some(bg) = s.bg {
                    self.fill(sx, ry, sw, ch, rgb(bg));
                }
                let mut fg = rgb(s.fg);
                if s.flags & FLAG_FAINT != 0 {
                    fg.a = 0.6;
                }
                let idx = (s.flags & FLAG_BOLD != 0) as usize | (((s.flags & FLAG_ITALIC != 0) as usize) << 1);
                if !s.text.trim().is_empty() {
                    self.cells(&s.text, s.cols, sx, ry, idx, fg);
                }
                if s.flags & FLAG_UNDERLINE != 0 {
                    self.fill(sx, ry + ch - 1.5, sw, 1.0, fg);
                }
                if s.flags & FLAG_STRIKE != 0 {
                    self.fill(sx, ry + ch / 2.0, sw, 1.0, fg);
                }
            }
        }
        // Velatura sopra il testo: si vede anche sulle celle con uno sfondo proprio.
        self.selection(p, x, y, 0.3);
        if let Some((cx, cy)) = p.copy_cursor {
            // Cursore del copy mode (al posto di quello del terminale).
            let color = p.cursor.and_then(|c| c.color).map(rgb).unwrap_or_else(|| rgb(p.cursor_color));
            let (cx, cy) = (x + cx as f32 * cw, y + cy as f32 * ch);
            let mut col = color;
            col.a = 0.45;
            self.fill(cx, cy, cw, ch, col);
            self.outline(cx, cy, cw, ch, color, 1.0);
        }
        if let Some(c) = p.cursor.filter(|_| !p.in_copy_mode()) {
            let cx = x + c.x as f32 * cw;
            let cy = y + c.y as f32 * ch;
            let color = c.color.map(rgb).unwrap_or_else(|| rgb(p.cursor_color));
            let shape = if focused { c.shape } else { CursorShape::BlockHollow };
            match shape {
                CursorShape::Block => {
                    let mut col = color;
                    col.a = 0.55;
                    self.fill(cx, cy, cw, ch, col);
                }
                CursorShape::BlockHollow => self.outline(cx, cy, cw, ch, color, 1.0),
                CursorShape::Bar => self.fill(cx, cy, 2.0, ch, color),
                CursorShape::Underline => self.fill(cx, cy + ch - 2.0, cw, 2.0, color),
            }
        }
        self.pop_clip();
    }

    /// Sottolinea un link individuato da `(start..=end, row)` sulla griglia di un pane.
    pub fn link_underline(&mut self, x: f32, y: f32, start: u16, end: u16, row: u16, color: Color) {
        let (cw, ch) = (self.r.cell_w, self.r.cell_h);
        let sx = x + start as f32 * cw;
        let w = (end.saturating_sub(start) + 1) as f32 * cw;
        let ry = y + row as f32 * ch;
        self.fill(sx, ry + ch - 1.5, w, 1.0, color);
    }

    /// Composizione IME disegnata in linea sulla griglia di un pane: testo carattere per
    /// cella (larghezza dalla tabella Unicode di libghostty), la parte convertita
    /// sottolineata e il caret IME come barra.
    #[allow(clippy::too_many_arguments)]
    pub fn ime_composition(
        &mut self,
        grid_x: f32,
        grid_y: f32,
        cell: (u16, u16),
        text: &str,
        attrs: &[u8],
        caret: usize,
        fg: Color,
        bg: Color,
    ) {
        let (cw, ch) = (self.r.cell_w, self.r.cell_h);
        let x0 = grid_x + cell.0 as f32 * cw;
        let y0 = grid_y + cell.1 as f32 * ch;
        let chars: Vec<char> = text.chars().collect();
        let total_w: f32 = chars.iter().map(|&c| codepoint_width(c).max(1) as f32 * cw).sum();
        self.fill(x0, y0, total_w, ch, bg);
        let fmt = self.r.formats[0].clone();
        let mut cx = x0;
        let mut caret_x = x0;
        for (i, &c) in chars.iter().enumerate() {
            if i == caret {
                caret_x = cx;
            }
            let w = codepoint_width(c).max(1) as f32 * cw;
            let mut buf = [0u8; 4];
            self.draw_text(c.encode_utf8(&mut buf), cx, y0, w + cw, ch, fg, &fmt);
            if i < attrs.len() && matches!(attrs[i], 1 | 2 | 5) {
                self.fill(cx, y0 + ch - 1.5, w, 1.0, fg);
            }
            cx += w;
        }
        if caret >= chars.len() {
            caret_x = cx;
        }
        self.fill(caret_x, y0, 1.5, ch, fg);
    }

    /// Testo di uno span del terminale che parte dalla cella in `sx` (riga in `ry`), stile
    /// `style` (indice di `formats`). Se ogni carattere occupa una cella i glifi del font si
    /// disegnano a passo fisso `cell_w`; i caratteri assenti dal font passano da DrawText (che
    /// sceglie un font di ripiego), uno per cella. Caratteri larghi e grafemi composti (span
    /// isolati) vanno sempre a DrawText.
    fn cells(&mut self, text: &str, cols: u16, sx: f32, ry: f32, style: usize, fg: Color) {
        let (cw, ch) = (self.r.cell_w, self.r.cell_h);
        let r = self.r;
        let glyphs = &r.glyphs[style];
        let one_per_cell = glyphs.face.is_some() && text.chars().count() == cols as usize;
        if !one_per_cell {
            // Larghezza extra per non tagliare glifi che sbordano (italic, emoji).
            self.draw_text(text, sx, ry, cols as f32 * cw + cw, ch, fg, &r.formats[style]);
            return;
        }
        let px = r.dpi / 96.0;
        let baseline = ((ry + r.baseline) * px).round() / px;
        self.glyph_ids.clear();
        let mut start = 0usize;
        for (i, c) in text.chars().enumerate() {
            let g = glyphs.get(c);
            if g != 0 {
                self.glyph_ids.push(g);
                continue;
            }
            self.glyph_run(glyphs, sx + start as f32 * cw, baseline, fg);
            let mut buf = [0u8; 4];
            self.draw_text(c.encode_utf8(&mut buf), sx + i as f32 * cw, ry, 2.0 * cw, ch, fg, &r.formats[style]);
            start = i + 1;
        }
        self.glyph_run(glyphs, sx + start as f32 * cw, baseline, fg);
    }

    /// Disegna (e svuota) i glifi accumulati in `glyph_ids`, uno per cella da `x`.
    fn glyph_run(&mut self, glyphs: &Glyphs, x: f32, baseline: f32, fg: Color) {
        let n = self.glyph_ids.len();
        if n == 0 {
            return;
        }
        let cw = self.r.cell_w;
        self.advances.clear();
        self.advances.resize(n, cw);
        let run = DWRITE_GLYPH_RUN {
            fontFace: std::mem::ManuallyDrop::new(glyphs.face.clone()),
            fontEmSize: glyphs.em,
            glyphCount: n as u32,
            glyphIndices: self.glyph_ids.as_ptr(),
            glyphAdvances: self.advances.as_ptr(),
            glyphOffsets: std::ptr::null(),
            isSideways: false.into(),
            bidiLevel: 0,
        };
        unsafe {
            self.brush.SetColor(&d2d(fg));
            // SAFETY: indici e avanzamenti hanno `n` elementi e vivono per tutta la chiamata.
            self.target.DrawGlyphRun(
                windows::Foundation::Numerics::Vector2 { x, y: baseline },
                &run,
                self.brush,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        drop(std::mem::ManuallyDrop::into_inner(run.fontFace));
        self.glyph_ids.clear();
    }
}

impl Draw<'_> {
    /// Rettangoli della selezione di un pane (righe del viewport) con opacità `alpha`.
    fn selection(&mut self, p: &VtPane, x: f32, y: f32, alpha: f32) {
        let (cw, ch) = (self.r.cell_w, self.r.cell_h);
        let mut c = rgb(p.sel_color);
        c.a = alpha;
        for (row, sel) in p.sel_rows.iter().enumerate() {
            if let Some((a, b)) = *sel {
                let cols = b.saturating_sub(a) + 1;
                self.fill(x + a as f32 * cw, y + row as f32 * ch, cols as f32 * cw, ch, c);
            }
        }
    }
}

// ---------- testo con stili e a capo automatico (anteprima Markdown, explorer) ----------

/// Stile di un tratto di testo dentro un layout; posizioni in unità UTF-16.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextRun {
    pub start: u32,
    pub len: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Usa il font monospazio del terminale.
    pub mono: bool,
    /// Barrato.
    pub strike: bool,
}

impl TextLayout {
    /// (larghezza minima = parola più lunga, larghezza naturale = riga più lunga) in DIP.
    pub fn widths(&self) -> (f32, f32) {
        unsafe {
            let min = self.0.DetermineMinWidth().unwrap_or(0.0);
            let mut m = DWRITE_TEXT_METRICS::default();
            let nat = if self.0.GetMetrics(&mut m).is_ok() { m.widthIncludingTrailingWhitespace } else { min };
            (min, nat.max(min))
        }
    }

    /// Cambia la larghezza massima (a capo) e l'allineamento orizzontale (0 sinistra, 1 centro,
    /// 2 destra). Restituisce la nuova altezza.
    pub fn reflow(&self, width: f32, align: u8) -> f32 {
        use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING};
        unsafe {
            let _ = self.0.SetMaxWidth(width.max(1.0));
            let a = match align {
                1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            };
            let _ = self.0.SetTextAlignment(a);
            let mut m = DWRITE_TEXT_METRICS::default();
            if self.0.GetMetrics(&mut m).is_ok() { m.height } else { 0.0 }
        }
    }

    /// Dà a ogni riga l'altezza `line` DIP, qualunque font contenga. Restituisce la nuova altezza.
    pub fn line_spacing(&self, line: f32) -> f32 {
        use windows::Win32::Graphics::DirectWrite::DWRITE_LINE_SPACING_METHOD_UNIFORM;
        unsafe {
            // Linea di base al 72% della riga: il testo resta centrato a occhio.
            let _ = self.0.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, line * 0.72);
            let mut m = DWRITE_TEXT_METRICS::default();
            if self.0.GetMetrics(&mut m).is_ok() { m.height } else { line }
        }
    }

    /// Posizione (unità UTF-16) più vicina al punto, relativo all'origine del layout: dopo il
    /// carattere se il punto ne cade nella metà destra.
    pub fn hit(&self, x: f32, y: f32) -> u32 {
        use windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS;
        let mut trailing = windows::core::BOOL::default();
        let mut inside = windows::core::BOOL::default();
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            if self.0.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m).is_err() {
                return 0;
            }
        }
        m.textPosition + if trailing.as_bool() { m.length } else { 0 }
    }
}

impl Renderer {
    /// Layout di `text` largo al massimo `width` DIP, con a capo automatico (`wrap`) o su una
    /// riga sola. `family` vuoto = font monospazio del terminale. Restituisce layout e altezza.
    #[allow(clippy::too_many_arguments)]
    pub fn text_layout(
        &self,
        text: &str,
        family: &str,
        size: f32,
        bold: bool,
        width: f32,
        wrap: bool,
        runs: &[TextRun],
    ) -> Option<(TextLayout, f32)> {
        use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_WRAP};
        let fam = HSTRING::from(if family.is_empty() { self.font_family.as_str() } else { ui_ext::resolve_family(&self.dwrite, family) });
        let weight = if bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self
                .dwrite
                .CreateTextFormat(&fam, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size.max(1.0), &HSTRING::from("en-us"))
                .ok()?;
            format.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP }).ok()?;
            let layout = self.dwrite.CreateTextLayout(&wide, &format, width.max(1.0), 100_000.0).ok()?;
            let mono = HSTRING::from(self.font_family.as_str());
            for r in runs {
                let range = DWRITE_TEXT_RANGE { startPosition: r.start, length: r.len };
                if r.bold {
                    let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range);
                }
                if r.italic {
                    let _ = layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range);
                }
                if r.underline {
                    let _ = layout.SetUnderline(true, range);
                }
                if r.strike {
                    let _ = layout.SetStrikethrough(true, range);
                }
                if r.mono {
                    let _ = layout.SetFontFamilyName(&mono, range);
                    let _ = layout.SetFontSize(size * 0.9, range);
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            Some((TextLayout(layout), m.height))
        }
    }

    /// Larghezza in DIP di `text` nel font dell'interfaccia.
    pub fn ui_text_width(&self, text: &str) -> f32 {
        self.width_with(text, &self.ui_format)
    }

    fn width_with(&self, text: &str, format: &IDWriteTextFormat) -> f32 {
        let text = crate::entity::i18n::tr_str(text);
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, format, 10_000.0, 100.0) else { return 0.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_err() {
                return 0.0;
            }
            m.widthIncludingTrailingWhitespace
        }
    }
}

/// Rettangoli (x, y, w, h), relativi all'origine del layout, occupati dal tratto indicato.
pub fn range_rects(layout: &TextLayout, start: u32, len: u32) -> Vec<(f32, f32, f32, f32)> {
    use windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS;
    let layout = &layout.0;
    let mut count = 0u32;
    unsafe {
        let _ = layout.HitTestTextRange(start, len, 0.0, 0.0, None, &mut count);
        if count == 0 {
            return Vec::new();
        }
        let mut buf = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
        if layout.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut buf), &mut count).is_err() {
            return Vec::new();
        }
        buf.iter().take(count as usize).map(|m| (m.left, m.top, m.width, m.height)).collect()
    }
}

impl Draw<'_> {
    /// Disegna un layout creato con `Renderer::text_layout` con origine in (x, y).
    pub fn layout(&mut self, layout: &TextLayout, x: f32, y: f32, c: Color) {
        unsafe {
            self.brush.SetColor(&d2d(c));
            self.target.DrawTextLayout(
                windows::Foundation::Numerics::Vector2 { x, y },
                &layout.0,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }
}

/// Forme vettoriali semplici (icone dei programmi nei menu e nel launcher, src/boundary/ui/icons.rs).
impl Draw<'_> {
    pub fn fill_round(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, c: Color) {
        use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
        let (x, y) = self.pt(x, y);
        let c = self.c(c);
        let rr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: radius, radiusY: radius };
        unsafe {
            self.brush.SetColor(&d2d(c));
            self.target.FillRoundedRectangle(&rr, self.brush);
        }
    }

    /// Contorno di un rettangolo arrotondato, spesso `width` e tutto dentro il rettangolo.
    #[allow(clippy::too_many_arguments)]
    pub fn outline_round(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, c: Color, width: f32) {
        use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
        let (x, y) = self.pt(x, y);
        let c = self.c(c);
        let k = width / 2.0;
        let rect = D2D_RECT_F { left: x + k, top: y + k, right: x + w - k, bottom: y + h - k };
        let rr = D2D1_ROUNDED_RECT { rect, radiusX: (radius - k).max(0.0), radiusY: (radius - k).max(0.0) };
        unsafe {
            self.brush.SetColor(&d2d(c));
            self.target.DrawRoundedRectangle(&rr, self.brush, width, None);
        }
    }

    /// Testo in Segoe UI a `size` DIP (`semibold` = peso 600), centrato in verticale fra `y` e
    /// `y + h` e tagliato a `w`.
    #[allow(clippy::too_many_arguments)]
    pub fn ui_text_sized(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: Color, size: f32, semibold: bool) {
        let s = crate::entity::i18n::tr_str(s);
        match self.r.styled_format(size, if semibold { 600 } else { 400 }) {
            Some(f) => self.draw_text(s, x, y, w, h, c, &f),
            None => self.text(s, x, y, w, h, c, Font::Ui),
        }
    }

    /// Ellisse piena (`width` = None) o contorno con lo spessore indicato.
    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Color, width: Option<f32>) {
        use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;
        let (cx, cy) = self.pt(cx, cy);
        let c = self.c(c);
        let e = D2D1_ELLIPSE { point: windows::Foundation::Numerics::Vector2 { x: cx, y: cy }, radiusX: rx, radiusY: ry };
        unsafe {
            self.brush.SetColor(&d2d(c));
            match width {
                Some(w) => self.target.DrawEllipse(&e, self.brush, w, None),
                None => self.target.FillEllipse(&e, self.brush),
            }
        }
    }

    /// Riempie più contorni chiusi come una forma sola, con la regola pari-dispari: un contorno
    /// dentro un altro è un buco.
    pub fn fill_contours(&mut self, contours: &[Vec<(f32, f32)>], c: Color) {
        use windows::Foundation::Numerics::Vector2;
        use windows::Win32::Graphics::Direct2D::Common::{D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FILL_MODE_ALTERNATE};
        let c = self.c(c);
        unsafe {
            let Ok(geom) = self.r.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geom.Open() else { return };
            sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
            for pts in contours {
                let Some((&first, rest)) = pts.split_first() else { continue };
                let (x, y) = self.pt(first.0, first.1);
                sink.BeginFigure(Vector2 { x, y }, D2D1_FIGURE_BEGIN_FILLED);
                for &(x, y) in rest {
                    let (x, y) = self.pt(x, y);
                    sink.AddLine(Vector2 { x, y });
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            if sink.Close().is_err() {
                return;
            }
            self.brush.SetColor(&d2d(c));
            self.target.FillGeometry(&geom, self.brush, None);
        }
    }

    /// Spezzata con estremi e giunzioni arrotondati (`width` = Some) o poligono pieno (`None`).
    pub fn polyline(&mut self, pts: &[(f32, f32)], c: Color, width: Option<f32>) {
        use windows::Foundation::Numerics::Vector2;
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
        };
        use windows::Win32::Graphics::Direct2D::{D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES};
        let Some(&(x0, y0)) = pts.first() else { return };
        let (x0, y0) = self.pt(x0, y0);
        let c = self.c(c);
        unsafe {
            let Ok(geom) = self.r.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geom.Open() else { return };
            let filled = width.is_none();
            sink.BeginFigure(Vector2 { x: x0, y: y0 }, if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            for &(x, y) in &pts[1..] {
                let (x, y) = self.pt(x, y);
                sink.AddLine(Vector2 { x, y });
            }
            sink.EndFigure(if filled { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            if sink.Close().is_err() {
                return;
            }
            self.brush.SetColor(&d2d(c));
            match width {
                Some(w) => {
                    let props = D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 1.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                    };
                    let style = self.r.factory.CreateStrokeStyle(&props, None).ok();
                    self.target.DrawGeometry(&geom, self.brush, w, style.as_ref());
                }
                None => self.target.FillGeometry(&geom, self.brush, None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
    use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP,
        HDC, SelectObject,
    };

    /// Bitmap in memoria (32 bpp, dall'alto in basso) con un render target Direct2D sopra.
    struct Canvas {
        dc: HDC,
        bmp: HBITMAP,
        bits: *const u32,
        w: usize,
        h: usize,
        rt: ID2D1DCRenderTarget,
    }

    impl Canvas {
        fn new(r: &Renderer, w: i32, h: i32) -> Self {
            unsafe {
                let dc = CreateCompatibleDC(None);
                let bi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
                SelectObject(dc, bmp.into());
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                    dpiX: r.dpi,
                    dpiY: r.dpi,
                    ..Default::default()
                };
                let rt = r.factory.CreateDCRenderTarget(&props).unwrap();
                rt.BindDC(dc, &RECT { left: 0, top: 0, right: w, bottom: h }).unwrap();
                Self { dc, bmp, bits: bits as *const u32, w: w as usize, h: h as usize, rt }
            }
        }

        fn draw(&self, r: &Renderer, f: impl FnOnce(&mut Draw)) {
            unsafe {
                self.rt.BeginDraw();
                let brush = self.rt.CreateSolidColorBrush(&d2d(hex(0xffffff)), None).unwrap();
                let mut d = Draw::new(&self.rt, &brush, r);
                f(&mut d);
                self.rt.EndDraw(None, None).unwrap();
            }
        }

        /// Luminosità massima dei canali del pixel (x, y).
        fn bright(&self, x: usize, y: usize) -> u32 {
            let p = unsafe { *self.bits.add(y * self.w + x) };
            (p & 0xff).max((p >> 8) & 0xff).max((p >> 16) & 0xff)
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            unsafe {
                let _ = DeleteDC(self.dc);
                let _ = DeleteObject(self.bmp.into());
            }
        }
    }

    /// L'inchiostro dell'ultimo carattere di una riga lunga finisce nella sua cella, cioè
    /// subito prima del cursore: niente deriva fra testo e griglia, a più DPI e dimensioni.
    #[test]
    fn glyphs_stay_on_the_cell_grid() {
        for (dpi, pt) in [(96.0, 11.0), (120.0, 12.0), (144.0, 11.0), (144.0, 15.0), (192.0, 9.0)] {
            let r = Renderer::new(dpi, "Consolas", pt).unwrap();
            let px = dpi / 96.0;
            let cols = 100usize;
            let mut p = VtPane::new(cols as u16 + 10, 2, 0).unwrap();
            p.feed(b"\x1b[?25l");
            p.feed("M".repeat(cols).as_bytes());
            p.refresh();
            let cw_px = (r.cell_w * px).round() as usize;
            let ch_px = (r.cell_h * px).round() as usize;
            let c = Canvas::new(&r, (cw_px * (cols + 10)) as i32, (ch_px * 2) as i32);
            c.draw(&r, |d| d.pane(&p, 0.0, 0.0, c.w as f32 / px, c.h as f32 / px, true));
            let right = (0..c.w).rev().find(|&x| (0..ch_px).any(|y| c.bright(x, y) > 0x80)).unwrap();
            let left = (0..c.w).find(|&x| (0..ch_px).any(|y| c.bright(x, y) > 0x80)).unwrap();
            let end = cw_px * cols;
            assert!(right < end + 1 && right + cw_px > end, "dpi {dpi} pt {pt}: inchiostro fino a {right}, cursore a {end}");
            assert!(left < cw_px, "dpi {dpi} pt {pt}: primo inchiostro a {left}");
        }
    }

    /// Riquadro dell'inchiostro (bordi inclusi) di un glifo `code` da `size` DIP alla scala
    /// `k`, centrato nella zona (50, 50, 24, 24) di una tela 120×120.
    fn glyph_ink(code: char, size: f32, k: f32) -> (f32, f32, f32, f32) {
        let mut r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        r.set_icon_scale(k);
        let c = Canvas::new(&r, 120, 120);
        c.draw(&r, |d| {
            d.fill(0.0, 0.0, 120.0, 120.0, hex(0x000000));
            d.glyph(code, 50.0, 50.0, 24.0, 24.0, size, hex(0xffffff));
        });
        let on = |x: usize, y: usize| c.bright(x, y) > 0x60;
        let xs: Vec<usize> = (0..c.w).filter(|&x| (0..c.h).any(|y| on(x, y))).collect();
        let ys: Vec<usize> = (0..c.h).filter(|&y| (0..c.w).any(|x| on(x, y))).collect();
        assert!(!xs.is_empty(), "nessun inchiostro dal glifo {:X}", code as u32);
        (xs[0] as f32, *xs.last().unwrap() as f32 + 1.0, ys[0] as f32, *ys.last().unwrap() as f32 + 1.0)
    }

    /// Con la scala delle icone il glifo cresce attorno allo stesso centro, quello della zona.
    #[test]
    fn icon_scale_grows_around_the_center() {
        let size = |(x0, x1, y0, y1): (f32, f32, f32, f32)| (x1 - x0, (x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (w1, cx1, cy1) = size(glyph_ink(crate::entity::style::glyph::SETTINGS, 14.0, 1.0));
        let (w2, cx2, cy2) = size(glyph_ink(crate::entity::style::glyph::SETTINGS, 14.0, 1.5));
        assert!(w2 > w1 * 1.3 && w2 < w1 * 1.7, "larghezze {w1} → {w2}");
        assert!((cx1 - cx2).abs() <= 1.5 && (cy1 - cy2).abs() <= 1.5, "centro ({cx1}, {cy1}) → ({cx2}, {cy2})");
        assert!((cx1 - 62.0).abs() <= 1.5 && (cy1 - 62.0).abs() <= 1.5, "centro della zona ({cx1}, {cy1})");
    }

    /// Glifi dei comandi alle grandezze dello studio: l'inchiostro sta dentro il quadrato di
    /// `size` DIP centrato nella zona (peso ottico uniforme: nessun glifo sborda), e quelli
    /// simmetrici (chiudi, aggiungi, impostazioni, cerca) sono centrati entro 1 DIP.
    #[test]
    fn command_glyphs_fit_their_size_and_stay_centred() {
        use crate::entity::style::glyph as g;
        for (code, size, symmetric) in [
            (g::CANCEL, 10.0, true),
            (g::ADD, 14.0, true),
            (g::SETTINGS, 14.0, true),
            (g::SEARCH, 12.0, false),
            (g::CHEVRON_DOWN, 10.0, true),
            (g::CHEVRON_RIGHT_SMALL, 8.0, false),
            (g::CHEVRON_DOWN_SMALL, 8.0, false),
            (g::COMMAND_PROMPT, 12.0, true),
            (g::FOLDER, 14.0, false),
            (g::CHROME_CLOSE, 10.0, true),
        ] {
            let (x0, x1, y0, y1) = glyph_ink(code, size, 1.0);
            let b = crate::entity::style::glyph::glyph_box(crate::entity::geom::Rect::new(50.0, 50.0, 24.0, 24.0), size, 1.0);
            let tag = format!("{:X} a {size}", code as u32);
            assert!(x0 >= b.x - 1.0 && x1 <= b.x + b.w + 1.0 && y0 >= b.y - 1.0 && y1 <= b.y + b.h + 1.0, "{tag}: inchiostro ({x0}..{x1}, {y0}..{y1}) fuori da {b:?}");
            if symmetric {
                assert!(((x0 + x1) / 2.0 - 62.0).abs() <= 1.0 && ((y0 + y1) / 2.0 - 62.0).abs() <= 1.0, "{tag}: centro ({}, {})", (x0 + x1) / 2.0, (y0 + y1) / 2.0);
            }
        }
    }

    /// Contorno arrotondato: lati accesi, angolo vuoto; glifo di Segoe Fluent Icons (o MDL2)
    /// centrato nella zona data; Semibold più largo del peso normale.
    #[test]
    fn rounded_outline_fluent_glyph_and_semibold() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let c = Canvas::new(&r, 60, 60);
        c.draw(&r, |d| {
            d.fill(0.0, 0.0, 60.0, 60.0, hex(0x000000));
            d.outline_round(10.0, 10.0, 40.0, 40.0, 4.0, hex(0xffffff), 1.0);
        });
        assert!(c.bright(30, 10) > 0x80 && c.bright(10, 30) > 0x80 && c.bright(49, 30) > 0x80, "lati");
        assert!(c.bright(10, 10) < 0x40, "angolo arrotondato");
        assert_eq!(c.bright(30, 30), 0, "interno");
        let c = Canvas::new(&r, 40, 40);
        c.draw(&r, |d| {
            d.fill(0.0, 0.0, 40.0, 40.0, hex(0x000000));
            d.glyph(crate::entity::style::glyph::CANCEL, 10.0, 10.0, 20.0, 20.0, 10.0, hex(0xffffff));
        });
        let on = |x: usize, y: usize| c.bright(x, y) > 0x60;
        let xs: Vec<usize> = (0..c.w).filter(|&x| (0..c.h).any(|y| on(x, y))).collect();
        let ys: Vec<usize> = (0..c.h).filter(|&y| (0..c.w).any(|x| on(x, y))).collect();
        assert!(!xs.is_empty(), "nessun inchiostro dal glifo Cancel");
        let (w, cx, cy) = ((xs[xs.len() - 1] - xs[0]) as f32, (xs[0] + xs[xs.len() - 1]) as f32 / 2.0, (ys[0] + ys[ys.len() - 1]) as f32 / 2.0);
        assert!((4.0..=12.0).contains(&w), "larghezza {w}");
        assert!((cx - 19.5).abs() <= 2.0 && (cy - 19.5).abs() <= 2.0, "centro ({cx}, {cy})");
        assert!(r.ui_text_width_sized("claude-code", 12.0, true) > r.ui_text_width_sized("claude-code", 12.0, false));
    }

    /// Disegna una conversazione d'esempio in `SPRITZER_DUMP` per guardarla.
    /// `cargo test --lib dump_chat -- --ignored`
    #[test]
    #[ignore = "prova manuale: impostare SPRITZER_DUMP a una cartella"]
    fn dump_chat() {
        use crate::boundary::ui::chat::{View, block::Fold, log::Scene};
        use crate::entity::chat::options::Catalog;
        use crate::entity::chat::*;
        use crate::entity::geom::{Raster, Rect as Area};
        let Some(dir) = std::env::var_os("SPRITZER_DUMP").map(std::path::PathBuf::from) else { return };
        let mut c = Conversation::default();
        c.send(UserMessage::text("Sistema il parser e spiegami il flusso"), 1);
        let step = |id: &str, kind, title: &str, parent: Option<&str>, detail: Option<&str>| ChatEvent::Step {
            step: Step { id: id.into(), kind, title: title.into(), parent: parent.map(Into::into), detail: detail.map(Into::into), ..Default::default() },
        };
        let done = |id: &str| ChatEvent::StepDone { id: id.into(), status: StepStatus::Done, summary: None, output: Some("riga uno\nriga due".into()), exit_code: None };
        let md = "## Come funziona\n\nIl testo passa da **tre** fasi, vedi `parse()`.\n\n```mermaid\nflowchart LR\n  A[Testo] --> B{Blocchi?}\n  B -->|sì| C[Pezzi]\n  B -->|no| D[Fine]\n```\n\n<details><summary>Dettagli chiusi</summary>\n\nNascosto.\n\n</details>\n\n<details open><summary>Dettagli aperti</summary>\n\n| Fase | Tempo |\n|---|---|\n| Lettura | 2 ms |\n| Disegno | 4 ms |\n\n</details>\n";
        for e in [
            step("r", StepKind::Read, "src/parser.rs", None, None),
            step("s", StepKind::Search, "fn parse", None, None),
            step("x", StepKind::Execute, "cargo test", None, None),
            done("r"),
            done("s"),
            done("x"),
            ChatEvent::TextDone { item: "m".into(), text: Some(md.into()) },
            step("t1", StepKind::Task, "Cerca i punti d'ingresso", None, Some("Trova dove si chiama parse().")),
            step("t2", StepKind::Task, "Scrivi i test", None, Some("Aggiungi i test mancanti.")),
            step("a", StepKind::Read, "src/main.rs", Some("t1"), None),
            step("b", StepKind::Edit, "tests/parser.rs", Some("t2"), None),
            done("a"),
            step("a2", StepKind::Search, "parse(", Some("t1"), None),
            ChatEvent::StepOutput { id: "t1".into(), text: "Ho trovato **due** chiamate.".into(), replace: false },
        ] {
            c.apply(e, 2);
        }
        for (name, file, text) in [("Catppuccin Mocha", "scuro.png", None), ("Catppuccin Latte", "chiaro.png", Some(14.0))] {
            let t = crate::entity::theme::by_name(name);
            let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
            let (w, h) = (900, 1250);
            let body = Area::new(0.0, 0.0, w as f32, h as f32);
            let mut v = View::default();
            v.log.scene = Scene { base: dir.clone(), dark: t.is_dark(), text };
            v.composer.set_text("Aggiungi anche un caso con le tabelle");
            for i in 0..60 {
                v.layout(&r, body, &c, None);
                if i == 0 {
                    v.log.toggle(Fold::Row(1), true);
                    v.log.toggle(Fold::Row(5), true);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            v.layout_options(&r, &c, Engine::Claude, &Catalog::default());
            let canvas = Canvas::new(&r, w, h);
            canvas.draw(&r, |d| {
                d.fill(0.0, 0.0, body.w, body.h, hex(t.bg));
                v.draw(d, t, Engine::Claude, &c, true);
            });
            let bits = unsafe { std::slice::from_raw_parts(canvas.bits, canvas.w * canvas.h) };
            let pixels = bits.iter().flat_map(|p| [*p as u8, (*p >> 8) as u8, (*p >> 16) as u8, 255]).collect();
            let img = Raster { w: w as u32, h: h as u32, pixels, scale: 1.0 };
            crate::boundary::platform::win32::capture::save_png(&dir.join(file), &img).unwrap();
        }
    }

    /// Tempo di disegno di una schermata piena e colorata: glifi a passo fisso contro un
    /// DrawText per span. `cargo test --release bench_pane -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_pane() {
        let r = Renderer::new(144.0, "Consolas", 11.0).unwrap();
        let (cols, rows) = (200u16, 50u16);
        let mut p = VtPane::new(cols, rows, 0).unwrap();
        for i in 0..rows {
            let mut line = String::new();
            for w in 0..20 {
                line.push_str(&format!("\x1b[3{}m{}wörd─{:02} \x1b[0m", (i + w) % 8, if w % 3 == 0 { "\x1b[1m" } else { "" }, w));
            }
            p.feed(line.as_bytes());
            if i + 1 < rows {
                p.feed(b"\r\n");
            }
        }
        p.refresh();
        let spans: usize = p.lines.iter().map(Vec::len).sum();
        let px = r.dpi / 96.0;
        let c = Canvas::new(&r, (cols as f32 * r.cell_w * px) as i32, (rows as f32 * r.cell_h * px) as i32);
        let (w, h) = (c.w as f32 / px, c.h as f32 / px);
        // Budget di leggerezza (#105): 600 fotogrammi del pane, mediana e 95° percentile.
        for _ in 0..10 {
            c.draw(&r, |d| d.pane(&p, 0.0, 0.0, w, h, true));
        }
        let mut samples = Vec::with_capacity(600);
        for _ in 0..600 {
            let t = std::time::Instant::now();
            c.draw(&r, |d| d.pane(&p, 0.0, 0.0, w, h, true));
            samples.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let sorted = {
            let mut s = samples.clone();
            s.sort_by(|a, b| a.total_cmp(b));
            s
        };
        let median = sorted[sorted.len() / 2];
        let p95 = sorted[(sorted.len() * 95).div_ceil(100) - 1];
        let mean = samples.iter().sum::<f64>() / samples.len() as f64;
        println!(
            "pane 600 fotogrammi: mediana {median:.3} ms, p95 {p95:.3} ms, media {mean:.3} ms, min {:.3} ms, max {:.3} ms",
            sorted[0],
            sorted[sorted.len() - 1]
        );
        let n = 30;
        let t = std::time::Instant::now();
        for _ in 0..n {
            c.draw(&r, |d| d.pane(&p, 0.0, 0.0, w, h, true));
        }
        let glyphs = t.elapsed() / n;
        let t = std::time::Instant::now();
        for _ in 0..n {
            c.draw(&r, |d| {
                // Come prima: span ASCII interi, ogni carattere non ASCII da solo.
                let f = Font::Mono { bold: false, italic: false };
                for (row, line) in p.lines.iter().enumerate() {
                    let y = row as f32 * r.cell_h;
                    for s in line {
                        let mut run = String::new();
                        let mut start = s.col;
                        for (i, ch) in s.text.chars().enumerate() {
                            let x = s.col + i as u16;
                            if ch.is_ascii() {
                                if run.is_empty() {
                                    start = x;
                                }
                                run.push(ch);
                                continue;
                            }
                            if !run.is_empty() {
                                d.text(&run, start as f32 * r.cell_w, y, (run.len() + 1) as f32 * r.cell_w, r.cell_h, rgb(s.fg), f);
                                run.clear();
                            }
                            d.text(ch.encode_utf8(&mut [0; 4]), x as f32 * r.cell_w, y, 2.0 * r.cell_w, r.cell_h, rgb(s.fg), f);
                        }
                        if !run.is_empty() {
                            d.text(&run, start as f32 * r.cell_w, y, (run.len() + 1) as f32 * r.cell_w, r.cell_h, rgb(s.fg), f);
                        }
                    }
                }
            });
        }
        let drawtext = t.elapsed() / n;
        let t = std::time::Instant::now();
        for _ in 0..n {
            c.draw(&r, |d| d.fill(0.0, 0.0, w, h, hex(0x101010)));
        }
        let empty = t.elapsed() / n;
        println!("{spans} span: glifi {glyphs:?}/frame, DrawText per span {drawtext:?}/frame, frame vuoto {empty:?}");
    }
}
