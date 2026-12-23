//! Cattura interattiva di una regione dello schermo e salvataggio in PNG.
//!
//! `select_region` fotografa tutto lo schermo virtuale (tutti i monitor, `BitBlt` con
//! `CAPTUREBLT` in un DIB BGRA), apre una finestra overlay modale a schermo intero con lo schermo
//! attenuato e lascia trascinare col tasto sinistro la regione da catturare; `Esc` (o la
//! chiusura) annulla. Il ritaglio e la normalizzazione del trascinamento sono in
//! `entity::prompt::attachments`. `save_png` scrive il PNG con l'encoder di entity; la finestra
//! dell'app va nascosta prima con `window::Window::set_visible(false)` e rimostrata dopo.

use crate::entity::geom::Raster;
use crate::entity::i18n::{fill, tr};
use crate::entity::prompt::attachments::{self, MAX_SCREENSHOT_PIXELS};
use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection, CreatePen,
    CreateSolidBrush, DEFAULT_GUI_FONT, DIB_RGB_COLORS, DT_CALCRECT, DT_NOPREFIX, DT_SINGLELINE, DeleteDC, DeleteObject,
    DrawTextW, EndPaint, FillRect, GetDC, GetStockObject, HGDIOBJ, HOLLOW_BRUSH, InvalidateRect, PAINTSTRUCT, PS_SOLID,
    Rectangle, ReleaseDC, ROP_CODE, SRCCOPY, SelectObject, SetBkMode, SetTextColor, StretchDIBits, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, IDC_CROSS, LoadCursorW,
    MSG, PostQuitMessage, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetForegroundWindow,
    ShowWindow, SW_SHOW, TranslateMessage, WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_PAINT, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

struct Overlay {
    /// Schermo virtuale catturato (BGRA premoltiplicato, opaco).
    full: Raster,
    /// Copia attenuata dello schermo mostrata fuori dalla selezione.
    dim: Vec<u8>,
    /// Trascinamento in corso: punto iniziale e corrente in pixel dello schermo virtuale.
    selection: Option<((i32, i32), (i32, i32))>,
    dragging: bool,
    finished: bool,
    canceled: bool,
    /// Regione scelta (pixel dello schermo virtuale), valida a fine selezione.
    crop: Option<attachments::Crop>,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

/// Finestra dell'overlay a vista (0 se nessuna): serve ai test per inviarle gli input.
static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);

/// Fotografa lo schermo virtuale in un DIB 32bpp top-down e restituisce i pixel BGRA opachi e
/// l'origine dello schermo virtuale in pixel dello schermo.
fn capture_screen() -> Result<(Raster, (i32, i32)), String> {
    // SAFETY: le maniglie GDI create qui sono locali e rilasciate prima del ritorno; il buffer
    // del DIB resta valido finché la bitmap non viene eliminata.
    unsafe {
        // Fa applicare a DWM eventuali modifiche già chieste (finestra dell'app nascosta).
        let _ = DwmFlush();
        let origin = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        if w <= 0 || h <= 0 {
            return Err(tr("schermo non disponibile").to_string());
        }
        let (wu, hu) = (w as u32, h as u32);
        if wu as u64 * hu as u64 > MAX_SCREENSHOT_PIXELS {
            let (w, h) = (wu.to_string(), hu.to_string());
            return Err(fill("schermo troppo grande da catturare ({}×{})", &[&w, &h]));
        }
        let screen = GetDC(None);
        if screen.0.is_null() {
            return Err(tr("schermo non accessibile").to_string());
        }
        let dc = CreateCompatibleDC(Some(screen));
        if dc.0.is_null() {
            let _ = ReleaseDC(None, screen);
            return Err(tr("contesto grafico non disponibile").to_string());
        }
        let bi = dib_info(w, h);
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bmp = match CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) if !bits.is_null() => b,
            _ => {
                let _ = DeleteDC(dc);
                let _ = ReleaseDC(None, screen);
                return Err(tr("memoria per la cattura non disponibile").to_string());
            }
        };
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        let rop = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
        let copied = BitBlt(dc, 0, 0, w, h, Some(screen), origin.0, origin.1, rop);
        let mut pixels = Vec::new();
        if copied.is_ok() {
            let len = wu as usize * hu as usize * 4;
            pixels.resize(len, 0);
            std::ptr::copy_nonoverlapping(bits as *const u8, pixels.as_mut_ptr(), len);
        }
        let _ = SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(dc);
        let _ = ReleaseDC(None, screen);
        copied.map_err(|e| fill("cattura dello schermo non riuscita ({})", &[&e.message()]))?;
        // GDI non scrive il canale alfa: lo schermo è opaco, quindi BGRA premoltiplicato = BGRA.
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Ok((Raster { w: wu, h: hu, pixels, scale: 1.0 }, origin))
    }
}

fn dimmed(full: &Raster) -> Vec<u8> {
    let mut out = full.pixels.clone();
    for px in out.chunks_exact_mut(4) {
        for c in &mut px[..3] {
            *c = ((*c as u32 * 45) / 100) as u8;
        }
    }
    out
}

fn dib_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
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
    }
}

/// Posizione del mouse nei messaggi client (`lParam`, coordinate con segno a 16 bit).
fn mouse_pos(lp: LPARAM) -> (i32, i32) {
    let x = (lp.0 & 0xffff) as u16 as i16 as i32;
    let y = ((lp.0 >> 16) & 0xffff) as u16 as i16 as i32;
    (x, y)
}

/// Cornice bianca di 2 px e dimensione della regione in pixel.
///
/// # Safety
/// `hdc` è un contesto di disegno valido.
unsafe fn draw_frame_and_size(hdc: windows::Win32::Graphics::Gdi::HDC, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 2, COLORREF(0x00ffffff));
        let hollow = GetStockObject(HOLLOW_BRUSH);
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_brush = SelectObject(hdc, hollow);
        let _ = Rectangle(hdc, x, y, x + w, y + h);
        let _ = SelectObject(hdc, old_brush);
        let _ = SelectObject(hdc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));

        let mut text: Vec<u16> = format!("{w} × {h}").encode_utf16().collect();
        let font = GetStockObject(DEFAULT_GUI_FONT);
        let old_font = SelectObject(hdc, font);
        let _ = SetBkMode(hdc, TRANSPARENT);
        let mut measure = RECT::default();
        let _ = DrawTextW(hdc, &mut text, &mut measure, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        let (tw, th) = ((measure.right - measure.left).max(1), (measure.bottom - measure.top).max(1));
        let (bx, by) = if y >= th + 8 { (x, y - th - 6) } else { (x, y) };
        let box_rc = RECT { left: bx, top: by, right: bx + tw + 8, bottom: by + th + 4 };
        let bg = CreateSolidBrush(COLORREF(0));
        let _ = FillRect(hdc, &box_rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetTextColor(hdc, COLORREF(0x00ffffff));
        let mut trc = RECT { left: bx + 4, top: by + 2, right: bx + tw + 4, bottom: by + th + 2 };
        let _ = DrawTextW(hdc, &mut text, &mut trc, DT_SINGLELINE | DT_NOPREFIX);
        let _ = SelectObject(hdc, old_font);
    }
}

/// Istruzione in alto al centro dell'overlay, su una placca nera.
///
/// # Safety
/// `hdc` è un contesto di disegno valido.
unsafe fn draw_hint(hdc: windows::Win32::Graphics::Gdi::HDC, width: i32, text: &str) {
    unsafe {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let font = GetStockObject(DEFAULT_GUI_FONT);
        let old_font = SelectObject(hdc, font);
        let _ = SetBkMode(hdc, TRANSPARENT);
        let mut measure = RECT::default();
        let _ = DrawTextW(hdc, &mut wide, &mut measure, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        let (tw, th) = ((measure.right - measure.left).max(1), (measure.bottom - measure.top).max(1));
        let x = (width - tw - 16) / 2;
        let y = 28;
        let box_rc = RECT { left: x, top: y, right: x + tw + 16, bottom: y + th + 12 };
        let bg = CreateSolidBrush(COLORREF(0));
        let _ = FillRect(hdc, &box_rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetTextColor(hdc, COLORREF(0x00ffffff));
        let mut trc = RECT { left: x + 8, top: y + 6, right: x + tw + 8, bottom: y + th + 6 };
        let _ = DrawTextW(hdc, &mut wide, &mut trc, DT_SINGLELINE | DT_NOPREFIX);
        let _ = SelectObject(hdc, old_font);
    }
}

unsafe fn paint_overlay(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        OVERLAY.with(|cell| {
            let state = cell.borrow();
            let Some(o) = state.as_ref() else { return };
            let (w, h) = (o.full.w as i32, o.full.h as i32);
            let bi = dib_info(w, h);
            let _ = StretchDIBits(
                hdc,
                0,
                0,
                w,
                h,
                0,
                0,
                w,
                h,
                Some(o.dim.as_ptr().cast()),
                &bi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            let Some((start, end)) = o.selection else {
                draw_hint(hdc, w, tr("Trascina per selezionare una regione · Esc annulla"));
                return;
            };
            let Some(c) = attachments::drag_crop(start, end, o.full.w, o.full.h) else { return };
            let (cx, cy, cw, ch) = (c.x as i32, c.y as i32, c.w as i32, c.h as i32);
            if cw < 2 || ch < 2 {
                return;
            }
            let _ = StretchDIBits(
                hdc,
                cx,
                cy,
                cw,
                ch,
                cx,
                cy,
                cw,
                ch,
                Some(o.full.pixels.as_ptr().cast()),
                &bi,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            draw_frame_and_size(hdc, cx, cy, cw, ch);
        });
        let _ = EndPaint(hwnd, &ps);
    }
}

extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                paint_overlay(hwnd);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let p = mouse_pos(lp);
                OVERLAY.with(|cell| {
                    if let Some(o) = cell.borrow_mut().as_mut() {
                        o.selection = Some((p, p));
                        o.dragging = true;
                    }
                });
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let p = mouse_pos(lp);
                let mut moved = false;
                OVERLAY.with(|cell| {
                    if let Some(o) = cell.borrow_mut().as_mut()
                        && o.dragging
                        && let Some((start, _)) = o.selection
                    {
                        o.selection = Some((start, p));
                        moved = true;
                    }
                });
                if moved {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let p = mouse_pos(lp);
                let _ = ReleaseCapture();
                OVERLAY.with(|cell| {
                    if let Some(o) = cell.borrow_mut().as_mut() {
                        if o.dragging {
                            o.dragging = false;
                            let chosen = o
                                .selection
                                .and_then(|(start, _)| attachments::drag_crop(start, p, o.full.w, o.full.h))
                                .filter(|c| c.w >= 2 && c.h >= 2);
                            o.selection = chosen.map(|c| ((c.x as i32, c.y as i32), ((c.x + c.w) as i32, (c.y + c.h) as i32)));
                            if let Some(c) = chosen {
                                o.crop = Some(c);
                                o.finished = true;
                            } else {
                                o.selection = None;
                            }
                        }
                    }
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
                OVERLAY.with(|cell| {
                    if let Some(o) = cell.borrow_mut().as_mut() {
                        o.canceled = true;
                        o.finished = true;
                    }
                });
                LRESULT(0)
            }
            WM_CLOSE => {
                OVERLAY.with(|cell| {
                    if let Some(o) = cell.borrow_mut().as_mut() {
                        o.canceled = true;
                        o.finished = true;
                    }
                });
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

/// Fa scegliere e cattura una regione dello schermo: overlay modale su tutti i monitor con lo
/// schermo attenuato, trascina col tasto sinistro per scegliere (almeno 2×2 pixel), `Esc` o la
/// chiusura annullano. Restituisce il ritaglio in BGRA premoltiplicato opaco (`Ok(None)` se
/// annullato) o l'errore della cattura. Chi chiama nasconde prima la propria finestra.
pub fn select_region() -> Result<Option<Raster>, String> {
    let (full, origin) = capture_screen()?;
    let (w, h) = (full.w as i32, full.h as i32);
    let state = Overlay {
        dim: dimmed(&full),
        full,
        selection: None,
        dragging: false,
        finished: false,
        canceled: false,
        crop: None,
    };
    // SAFETY: la finestra è creata e distrutta su questo thread; lo stato sta nel thread-local.
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|e| fill("modulo non trovato ({})", &[&e.message()]))?;
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(overlay_proc),
        hInstance: instance.into(),
        hCursor: unsafe { LoadCursorW(None, IDC_CROSS).unwrap_or_default() },
        lpszClassName: w!("SpritzerCapture"),
        ..Default::default()
    };
    // Una seconda registrazione fallisce senza danni.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::RegisterClassExW(&wc);
    }
    OVERLAY.with(|cell| *cell.borrow_mut() = Some(state));
    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("SpritzerCapture"),
            w!("SpritzerCapture"),
            WS_POPUP,
            origin.0,
            origin.1,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )
    } {
        Ok(h) => h,
        Err(e) => {
            OVERLAY.with(|cell| cell.borrow_mut().take());
            return Err(fill("finestra di cattura non creata ({})", &[&e.message()]));
        }
    };
    OVERLAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
    let mut msg = MSG::default();
    loop {
        let done = OVERLAY.with(|cell| cell.borrow().as_ref().is_some_and(|o| o.finished));
        if done {
            break;
        }
        // Solo i messaggi dell'overlay: la finestra dell'app è nascosta e non deve ricevere
        // risvegli o timer mentre il gestore è dentro `select_region`.
        let r = unsafe { GetMessageW(&mut msg, Some(hwnd), 0, 0) };
        if r.0 <= 0 {
            // WM_QUIT: si annulla e lo si ripropone al ciclo principale.
            unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            OVERLAY.with(|cell| {
                if let Some(o) = cell.borrow_mut().as_mut() {
                    o.canceled = true;
                    o.finished = true;
                }
            });
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    OVERLAY_HWND.store(0, Ordering::SeqCst);
    unsafe {
        let _ = ReleaseCapture();
        let _ = DestroyWindow(hwnd);
    }
    let Some(state) = OVERLAY.with(|cell| cell.borrow_mut().take()) else { return Ok(None) };
    if state.canceled {
        return Ok(None);
    }
    let Some(c) = state.crop else { return Ok(None) };
    attachments::crop(&state.full, c.x, c.y, c.w, c.h)
        .map(Some)
        .ok_or_else(|| tr("ritaglio dello screenshot non riuscito").to_string())
}

/// Salva `img` come PNG in `path` (crea le cartelle mancanti). Restituisce i byte scritti; la
/// codifica è quella di entity (stessi limiti di uno screenshot). Scrittura atomica: file
/// temporaneo accanto e rinomina.
pub fn save_png(path: &Path, img: &Raster) -> Result<usize, String> {
    let bytes = attachments::encode_png(img).map_err(|e| e.message())?;
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)
            .map_err(|e| fill("cartella degli screenshot non creabile: {}", &[&e.to_string()]))?;
    }
    let tmp = path.with_extension("png.tmp");
    let written = std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(fill("salvataggio dello screenshot non riuscito: {}", &[&e.to_string()]));
    }
    Ok(bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(w: u32, h: u32) -> Raster {
        Raster { w, h, pixels: vec![0x40; (w * h * 4) as usize], scale: 1.0 }
    }

    #[test]
    fn save_png_creates_the_folder_and_writes_a_valid_png() {
        let dir = std::env::temp_dir().join(format!("spritzer-capture-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("captures").join("screenshot-prova.png");
        let img = raster(3, 2);
        let bytes = save_png(&path, &img).expect("PNG salvato");
        assert_eq!(bytes, attachments::encode_png(&img).unwrap().len());
        let on_disk = std::fs::read(&path).unwrap();
        assert_eq!(on_disk, attachments::encode_png(&img).unwrap());
        assert_eq!(&on_disk[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        assert_eq!(u32::from_be_bytes([on_disk[16], on_disk[17], on_disk[18], on_disk[19]]), 3);
        assert_eq!(u32::from_be_bytes([on_disk[20], on_disk[21], on_disk[22], on_disk[23]]), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_png_reports_an_error_when_the_destination_is_not_writable() {
        // Una cartella al posto del file: la rinomina fallisce e l'errore è localizzato.
        let dir = std::env::temp_dir().join(format!("spritzer-capture-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("x.png")).unwrap();
        let err = save_png(&dir.join("x.png"), &raster(2, 2)).expect_err("salvataggio rifiutato");
        assert!(err.contains("salvataggio") || err.contains("saving"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screenshot_too_large_is_refused_before_writing() {
        let dir = std::env::temp_dir().join(format!("spritzer-capture-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("big.png");
        let mut img = raster(1, 1);
        img.w = 10_000;
        img.h = 10_000;
        let err = save_png(&path, &img).expect_err("troppo grande");
        assert!(err.contains("troppo grande") || err.contains("too large"), "{err}");
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn wait_overlay() -> HWND {
        for _ in 0..500 {
            let h = OVERLAY_HWND.load(Ordering::SeqCst);
            if h != 0 {
                return HWND(h as _);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("overlay di cattura non comparso");
    }

    fn post(hwnd: HWND, msg: u32, wp: usize, lp: isize) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), msg, WPARAM(wp), LPARAM(lp));
        }
    }

    fn mouse_lp(x: i32, y: i32) -> isize {
        (((y as u16 as isize) << 16) | x as u16 as isize) as isize
    }

    /// Prova vera dell'overlay: `Esc` annulla e lo schermo non viene allegato. Apre una
    /// finestra a schermo intero, quindi è ignorato di default.
    #[test]
    #[ignore = "apre un overlay a schermo intero"]
    fn overlay_cancels_with_esc() {
        let helper = std::thread::spawn(|| {
            let hwnd = wait_overlay();
            std::thread::sleep(std::time::Duration::from_millis(50));
            post(hwnd, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
        });
        let result = select_region();
        helper.join().unwrap();
        assert!(matches!(result, Ok(None)), "{result:?}");
    }

    /// Prova vera dell'overlay: trascinamento da (100,100) a (180,140) cattura una regione
    /// 80×40 con i pixel dello schermo.
    #[test]
    #[ignore = "apre un overlay a schermo intero"]
    fn overlay_drag_crops_the_chosen_region() {
        let helper = std::thread::spawn(|| {
            let hwnd = wait_overlay();
            std::thread::sleep(std::time::Duration::from_millis(50));
            post(hwnd, WM_LBUTTONDOWN, 0, mouse_lp(100, 100));
            post(hwnd, WM_MOUSEMOVE, 0, mouse_lp(140, 120));
            post(hwnd, WM_MOUSEMOVE, 0, mouse_lp(180, 140));
            post(hwnd, WM_LBUTTONUP, 0, mouse_lp(180, 140));
        });
        let result = select_region();
        helper.join().unwrap();
        let img = result.expect("cattura riuscita").expect("regione scelta");
        assert_eq!((img.w, img.h), (80, 40));
        assert_eq!(img.pixels.len(), 80 * 40 * 4);
        assert!(img.pixels.chunks_exact(4).all(|px| px[3] == 255));
    }
}
