//! Disegno trasparente sopra le altre finestre dell'app (la freccia dal Prompt Cleaner staccato al
//! terminale): una finestra senza cornice che non riceve né mouse né fuoco, dipinta con lo stesso
//! [`Draw`] delle altre e composta dal sistema con l'alfa di ogni pixel.

use super::{Draw, Renderer, Window, d2d, hex};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_RENDER_TARGET_PROPERTIES, ID2D1DCRenderTarget, ID2D1SolidColorBrush};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

const CLASS: PCWSTR = w!("SpritzerOverlay");

/// Zona dello schermo in pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Bitmap in memoria grande come la zona, con il render target che ci disegna sopra.
struct Bitmap {
    dc: HDC,
    bmp: HBITMAP,
    size: (i32, i32),
    #[cfg_attr(not(test), allow(dead_code))]
    bits: *const u32,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
}

impl Bitmap {
    fn new(r: &Renderer, w: i32, h: i32) -> Result<Self> {
        // SAFETY: bitmap e contesto appena creati, liberati in `Drop` anche se un passo fallisce.
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                ..Default::default()
            };
            let target = r.factory.CreateDCRenderTarget(&props)?;
            let brush = target.CreateSolidColorBrush(&d2d(hex(0xffffff)), None)?;
            let info = BITMAPINFO {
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
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            SelectObject(dc, bmp.into());
            let out = Self { dc, bmp, size: (w, h), bits: bits as *const u32, target, brush };
            out.target.BindDC(dc, &RECT { left: 0, top: 0, right: w, bottom: h })?;
            Ok(out)
        }
    }

    /// Ripulisce la bitmap e ci disegna, in DIP di uno schermo a `dpi`.
    fn draw(&self, r: &Renderer, dpi: f32, draw: impl FnOnce(&mut Draw)) -> Result<()> {
        unsafe {
            self.target.SetDpi(dpi, dpi);
            self.target.BeginDraw();
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
        }
        draw(&mut Draw::new(&self.target, &self.brush, r));
        unsafe { self.target.EndDraw(None, None) }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp.into());
        }
    }
}

/// Finestra trasparente sopra tutte le altre, che sparisce quando `owner` va a icona. Mouse e
/// tastiera la attraversano; non compare nella barra delle applicazioni né in Alt+Tab.
pub struct Overlay {
    hwnd: HWND,
    owner: isize,
    bitmap: Option<Bitmap>,
    shown: bool,
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

impl Overlay {
    /// Nasce nascosta. Il sistema la chiude insieme a `owner`.
    pub fn new(owner: Window) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            // Dalla seconda volta la classe c'è già: l'errore si ignora.
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: instance.into(),
                lpszClassName: CLASS,
                ..Default::default()
            });
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(owner.hwnd()),
                None,
                Some(instance.into()),
                None,
            )?;
            Ok(Self { hwnd, owner: owner.id(), bitmap: None, shown: false })
        }
    }

    pub fn owned_by(&self, w: Window) -> bool {
        self.owner == w.id()
    }

    /// Disegna in `area` (DIP di uno schermo a `dpi`, con l'origine nel suo angolo) e la mostra lì.
    pub fn show(&mut self, r: &Renderer, area: Area, dpi: f32, draw: impl FnOnce(&mut Draw)) -> Result<()> {
        if area.w <= 0 || area.h <= 0 {
            self.hide();
            return Ok(());
        }
        if self.bitmap.as_ref().is_none_or(|b| b.size != (area.w, area.h)) {
            self.bitmap = None;
            self.bitmap = Some(Bitmap::new(r, area.w, area.h)?);
        }
        let Some(b) = &self.bitmap else { return Ok(()) };
        if let Err(e) = b.draw(r, dpi, draw) {
            // Scheda video reimpostata: la bitmap si rifà al prossimo disegno.
            self.bitmap = None;
            return Err(e);
        }
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT { x: area.x, y: area.y }),
                Some(&SIZE { cx: area.w, cy: area.h }),
                Some(b.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
            if !self.shown {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                self.shown = true;
            }
        }
        Ok(())
    }

    pub fn hide(&mut self) {
        if std::mem::take(&mut self.shown) {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fuori dal disegno la bitmap resta trasparente; il colore è premoltiplicato per l'alfa, come
    /// lo vuole il sistema.
    #[test]
    fn bitmap_keeps_the_background_transparent() {
        let r = Renderer::new(96.0, "Consolas", 11.0).unwrap();
        let b = Bitmap::new(&r, 80, 40).unwrap();
        let at = |x: usize, y: usize| unsafe { *b.bits.add(y * 80 + x) };
        b.draw(&r, 192.0, |d| {
            d.fill(5.0, 5.0, 10.0, 5.0, hex(0xff0000));
            d.fill(20.0, 5.0, 10.0, 5.0, hex(0xff0000).with_alpha(0.5));
        })
        .unwrap();
        assert_eq!(at(0, 0), 0);
        // A 192 DPI un DIP sono due pixel.
        assert_eq!(at(20, 15), 0xffff_0000);
        let half = at(50, 15);
        assert!((0x7e..=0x81).contains(&(half >> 24)) && half >> 24 == (half >> 16) & 0xff, "{half:x}");
        // Il disegno dopo riparte da vuoto.
        b.draw(&r, 96.0, |_| {}).unwrap();
        assert_eq!(at(20, 15), 0);
    }
}
