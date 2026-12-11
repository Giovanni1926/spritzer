//! Direct2D + DirectWrite: render target sulla finestra, formati di testo e metriche cella.

use crate::term::pane::{CursorShape, FLAG_BOLD, FLAG_FAINT, FLAG_ITALIC, FLAG_STRIKE, FLAG_UNDERLINE, VtPane};
use libghostty_vt::style::RgbColor;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D_SIZE_U, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_METRICS,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteFont1, IDWriteFontCollection,
    IDWriteTextFormat,
};
use windows::core::Interface;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{HSTRING, Result};

pub fn rgb(c: RgbColor) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r as f32 / 255.0, g: c.g as f32 / 255.0, b: c.b as f32 / 255.0, a: 1.0 }
}

pub fn hex(v: u32) -> D2D1_COLOR_F {
    rgb(RgbColor { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 })
}

pub struct Renderer {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    /// regular, bold, italic, bold+italic
    formats: [IDWriteTextFormat; 4],
    pub ui_format: IDWriteTextFormat,
    pub cell_w: f32,
    pub cell_h: f32,
    pub dpi: f32,
    font_family: String,
    font_size_pt: f32,
}

impl Renderer {
    pub fn new(dpi: f32, font_family: &str, font_size_pt: f32) -> Result<Self> {
        let factory: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let (formats, ui_format) = make_formats(&dwrite, font_family, font_size_pt)?;
        let mut r = Self {
            factory,
            dwrite,
            target: None,
            brush: None,
            formats,
            ui_format,
            cell_w: 8.0,
            cell_h: 16.0,
            dpi,
            font_family: font_family.to_string(),
            font_size_pt,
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
        // Allinea a pixel fisici per evitare sbavature fra celle.
        let px = self.dpi / 96.0;
        self.cell_w = ((m.widthIncludingTrailingWhitespace / 10.0) * px).round().max(1.0) / px;
        self.cell_h = (m.height * px).ceil().max(1.0) / px;
        Ok(())
    }

    pub fn set_dpi(&mut self, dpi: f32) -> Result<()> {
        self.dpi = dpi;
        if let Some(t) = &self.target {
            unsafe { t.SetDpi(dpi, dpi) };
        }
        self.measure()
    }

    pub fn set_font_size(&mut self, pt: f32) -> Result<()> {
        self.font_size_pt = pt.clamp(6.0, 48.0);
        let (formats, ui) = make_formats(&self.dwrite, &self.font_family, self.font_size_pt)?;
        self.formats = formats;
        self.ui_format = ui;
        self.measure()
    }

    pub fn font_size(&self) -> f32 {
        self.font_size_pt
    }

    /// Formato monospazio del terminale (editor di file e blocchi di codice).
    pub fn mono_format(&self, bold: bool, italic: bool) -> IDWriteTextFormat {
        self.formats[bold as usize | ((italic as usize) << 1)].clone()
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
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let target = unsafe { self.factory.CreateHwndRenderTarget(&props, &hprops)? };
        let brush = unsafe { target.CreateSolidColorBrush(&hex(0xffffff), None)? };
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
    pub fn client_dip(&self, hwnd: HWND) -> (f32, f32) {
        let mut rc = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut rc) };
        let s = 96.0 / self.dpi;
        ((rc.right - rc.left) as f32 * s, (rc.bottom - rc.top) as f32 * s)
    }

    /// Esegue un frame. `draw` riceve un contesto di disegno.
    pub fn frame(&mut self, hwnd: HWND, bg: D2D1_COLOR_F, draw: impl FnOnce(&mut Draw)) -> Result<()> {
        self.ensure_target(hwnd)?;
        let target = self.target.clone().unwrap();
        let brush = self.brush.clone().unwrap();
        unsafe {
            target.BeginDraw();
            target.Clear(Some(&bg));
        }
        let mut d = Draw { target: &target, brush: &brush, r: self };
        draw(&mut d);
        let res = unsafe { target.EndDraw(None, None) };
        if res.is_err() {
            // Device perso (driver/GPU reset): ricreato al prossimo frame.
            self.target = None;
            self.brush = None;
        }
        Ok(())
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
    let ui = mk(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, &HSTRING::from("Segoe UI"), 9.0 * 96.0 / 72.0)?;
    Ok((formats, ui))
}

pub struct Draw<'a> {
    target: &'a ID2D1HwndRenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    pub r: &'a Renderer,
}

impl Draw<'_> {
    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&c);
            self.target.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, self.brush);
        }
    }

    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, c: D2D1_COLOR_F, width: f32) {
        unsafe {
            self.brush.SetColor(&c);
            let r = D2D_RECT_F { left: x + width / 2.0, top: y + width / 2.0, right: x + w - width / 2.0, bottom: y + h - width / 2.0 };
            self.target.DrawRectangle(&r, self.brush, width, None);
        }
    }

    pub fn text(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: D2D1_COLOR_F, format: &IDWriteTextFormat) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.brush.SetColor(&c);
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

    pub fn ui_text(&mut self, s: &str, x: f32, y: f32, w: f32, h: f32, c: D2D1_COLOR_F) {
        let f = self.r.ui_format.clone();
        self.text(s, x, y, w, h, c, &f);
    }

    pub fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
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
                let fmt = self.r.formats[idx].clone();
                if !s.text.trim().is_empty() {
                    // Larghezza extra per non tagliare glifi che sbordano (italic, emoji).
                    self.text(&s.text, sx, ry, sw + cw, ch, fg, &fmt);
                }
                if s.flags & FLAG_UNDERLINE != 0 {
                    self.fill(sx, ry + ch - 1.5, sw, 1.0, fg);
                }
                if s.flags & FLAG_STRIKE != 0 {
                    self.fill(sx, ry + ch / 2.0, sw, 1.0, fg);
                }
            }
        }
        if let Some(c) = p.cursor {
            let cx = x + c.x as f32 * cw;
            let cy = y + c.y as f32 * ch;
            let color = c.color.map(rgb).unwrap_or(hex(0xf5e0dc));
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
}

impl Renderer {
    /// Layout di `text` largo al massimo `width` DIP, con a capo automatico (`wrap`) o su una
    /// riga sola. `family` vuoto = font monospazio del terminale. Restituisce layout e altezza.
    pub fn text_layout(
        &self,
        text: &str,
        family: &str,
        size: f32,
        bold: bool,
        width: f32,
        wrap: bool,
        runs: &[TextRun],
    ) -> Option<(windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, f32)> {
        use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_WRAP};
        let fam = HSTRING::from(if family.is_empty() { self.font_family.as_str() } else { family });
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
                if r.mono {
                    let _ = layout.SetFontFamilyName(&mono, range);
                    let _ = layout.SetFontSize(size * 0.9, range);
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            Some((layout, m.height))
        }
    }

    /// Larghezza in DIP di `text` nel font dell'interfaccia.
    pub fn ui_text_width(&self, text: &str) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &self.ui_format, 10_000.0, 100.0) else { return 0.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_err() {
                return 0.0;
            }
            m.widthIncludingTrailingWhitespace
        }
    }
}

/// Rettangoli (x, y, w, h), relativi all'origine del layout, occupati dal tratto indicato.
pub fn range_rects(layout: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, start: u32, len: u32) -> Vec<(f32, f32, f32, f32)> {
    use windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS;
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
    pub fn layout(&mut self, layout: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout, x: f32, y: f32, c: D2D1_COLOR_F) {
        unsafe {
            self.brush.SetColor(&c);
            self.target.DrawTextLayout(
                windows::Foundation::Numerics::Vector2 { x, y },
                layout,
                self.brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
    }
}
