//! Piccola finestra modale con un campo di testo (es. nome del branch di un nuovo worktree),
//! nei colori del tema. Invio conferma, Esc o chiusura annullano.

use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

/// Colori `0xRRGGBB` del tema.
#[derive(Clone, Copy)]
pub struct Colors {
    pub bg: u32,
    pub fg: u32,
    pub muted: u32,
    pub field: u32,
    pub accent: u32,
    pub warn: u32,
    pub err: u32,
}

struct Ui {
    label: String,
    hint: String,
    colors: Colors,
    bg: HBRUSH,
    field: HBRUSH,
    font: HFONT,
    edit: HWND,
    scale: f32,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// `Some(true)` confermato, `Some(false)` annullato.
    static DONE: Cell<Option<bool>> = const { Cell::new(None) };
}

fn cref(c: u32) -> COLORREF {
    COLORREF(((c >> 16) & 0xff) | (c & 0xff00) | ((c & 0xff) << 16))
}

fn is_dark(c: u32) -> bool {
    let (r, g, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
    (r * 299 + g * 587 + b * 114) / 1000 < 128
}

/// Bordo dei dialoghi, dei campi e dei pulsanti: `borderStrong` calcolato dai colori del dialogo
/// (src/entity/style.rs).
pub(super) fn border_strong(c: &Colors) -> u32 {
    crate::entity::theme::mix(c.bg, c.fg, if is_dark(c.bg) { 0.22 } else { 0.26 })
}

/// Aspetto della finestra di un dialogo (#101): barra del titolo scura nei temi scuri, angoli
/// arrotondati e ombra di DWM, bordo `borderStrong`. Angoli e colore del bordo ci sono solo su
/// Windows 11; su Windows 10 restano quelli di sistema.
///
/// # Safety
/// `hwnd` è una finestra valida del thread chiamante.
pub(super) unsafe fn style_dialog(hwnd: HWND, colors: &Colors) {
    use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    let dark: i32 = is_dark(colors.bg) as i32;
    let corner = DWMWCP_ROUND;
    let border = cref(border_strong(colors));
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, size_of_val(&corner) as u32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, size_of_val(&border) as u32);
    }
}

/// Riquadro arrotondato di raggio `radius` px pieno di `fill` con il bordo `border` da 1 px
/// (campi e pulsanti dei dialoghi).
///
/// # Safety
/// `hdc` è un contesto di disegno valido.
pub(super) unsafe fn round_box(hdc: HDC, rc: &RECT, radius: i32, fill: u32, border: u32) {
    unsafe {
        let brush = CreateSolidBrush(cref(fill));
        let pen = CreatePen(PS_SOLID, 1, cref(border));
        let ob = SelectObject(hdc, brush.into());
        let op = SelectObject(hdc, pen.into());
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, 2 * radius, 2 * radius);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        let _ = DeleteObject(brush.into());
        let _ = DeleteObject(pen.into());
    }
}

/// Chiede un testo. `None` se annullato (o se il testo confermato è vuoto). Con `secret` il
/// campo mostra pallini al posto dei caratteri (password).
pub fn prompt(owner: HWND, title: &str, label: &str, initial: &str, colors: Colors, secret: bool) -> Option<String> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("SpritzerPrompt"),
            ..Default::default()
        };
        // Una seconda registrazione fallisce senza danni.
        RegisterClassExW(&wc);

        let scale = GetDpiForWindow(owner).max(96) as f32 / 96.0;
        let px = |v: f32| (v * scale).round() as i32;
        let (cw, ch) = (px(440.0), px(132.0));
        // Dimensione esterna per un'area client cw×ch.
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let mut frame = RECT { left: 0, top: 0, right: cw, bottom: ch };
        let _ = AdjustWindowRectEx(&mut frame, style, false, WS_EX_DLGMODALFRAME);
        let (ww, wh) = (frame.right - frame.left, frame.bottom - frame.top);
        let mut or = RECT::default();
        let _ = GetWindowRect(owner, &mut or);
        let x = or.left + ((or.right - or.left) - ww) / 2;
        let y = or.top + ((or.bottom - or.top) - wh) / 3;

        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            w!("SpritzerPrompt"),
            &HSTRING::from(title),
            style,
            x,
            y,
            ww,
            wh,
            Some(owner),
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        style_dialog(hwnd, &colors);

        let mut lf = LOGFONTW { lfHeight: -px(14.0), lfWeight: 400, lfQuality: CLEARTYPE_QUALITY, ..Default::default() };
        for (i, c) in "Segoe UI".encode_utf16().enumerate() {
            lf.lfFaceName[i] = c;
        }
        let font = CreateFontIndirectW(&lf);
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            &HSTRING::from(initial),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32 | if secret { ES_PASSWORD as u32 } else { 0 }),
            px(24.0),
            px(48.0),
            cw - px(48.0),
            px(22.0),
            Some(hwnd),
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));

        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                label: label.to_string(),
                hint: crate::entity::i18n::tr("Invio conferma · Esc annulla").into(),
                colors,
                bg: CreateSolidBrush(cref(colors.bg)),
                field: CreateSolidBrush(cref(colors.field)),
                font,
                edit,
                scale,
            })
        });
        DONE.with(|d| d.set(None));

        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        // La finestra è attiva e in primo piano: la X della barra del titolo si evidenzia.
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));

        let mut msg = MSG::default();
        while DONE.with(|d| d.get()).is_none() {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                // WM_QUIT: si annulla e lo si ripropone al ciclo principale.
                PostQuitMessage(msg.wParam.0 as i32);
                DONE.with(|d| d.set(Some(false)));
                break;
            }
            if msg.message == WM_KEYDOWN && (msg.hwnd == edit || msg.hwnd == hwnd) {
                if msg.wParam.0 == VK_RETURN.0 as usize {
                    DONE.with(|d| d.set(Some(true)));
                    continue;
                }
                if msg.wParam.0 == VK_ESCAPE.0 as usize {
                    DONE.with(|d| d.set(Some(false)));
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let ok = DONE.with(|d| d.get()) == Some(true);
        let text = if ok {
            let n = GetWindowTextLengthW(edit).max(0) as usize;
            let mut buf = vec![0u16; n + 1];
            let got = GetWindowTextW(edit, &mut buf).max(0) as usize;
            String::from_utf16_lossy(&buf[..got]).trim().to_string()
        } else {
            String::new()
        };
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
        if let Some(u) = UI.with(|u| u.borrow_mut().take()) {
            let _ = DeleteObject(u.bg.into());
            let _ = DeleteObject(u.field.into());
            let _ = DeleteObject(u.font.into());
        }
        let _ = SetForegroundWindow(owner);
        let _ = SetFocus(Some(owner));
        (ok && !text.is_empty()).then_some(text)
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE => {
                DONE.with(|d| d.set(Some(false)));
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                UI.with(|u| {
                    if let Some(u) = u.borrow().as_ref() {
                        let mut rc = RECT::default();
                        let _ = GetClientRect(hwnd, &mut rc);
                        FillRect(hdc, &rc, u.bg);
                        let px = |v: f32| (v * u.scale).round() as i32;
                        // Cornice del campo.
                        let mut er = RECT::default();
                        let _ = GetWindowRect(u.edit, &mut er);
                        let mut pts = [windows::Win32::Foundation::POINT { x: er.left, y: er.top }, windows::Win32::Foundation::POINT { x: er.right, y: er.bottom }];
                        MapWindowPoints(None, Some(hwnd), &mut pts);
                        let frame = RECT { left: pts[0].x - px(8.0), top: pts[0].y - px(6.0), right: pts[1].x + px(8.0), bottom: pts[1].y + px(6.0) };
                        // Campo con la tastiera: raggio 4 e bordo `accent` (#100, #101).
                        round_box(hdc, &frame, px(4.0), u.colors.field, u.colors.accent);

                        let old = SelectObject(hdc, u.font.into());
                        SetBkMode(hdc, TRANSPARENT);
                        SetTextColor(hdc, cref(u.colors.fg));
                        let mut lw: Vec<u16> = u.label.encode_utf16().collect();
                        let mut lr = RECT { left: px(16.0), top: px(12.0), right: rc.right - px(16.0), bottom: px(34.0) };
                        DrawTextW(hdc, &mut lw, &mut lr, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
                        SetTextColor(hdc, cref(u.colors.muted));
                        let mut hw: Vec<u16> = u.hint.encode_utf16().collect();
                        let mut hr = RECT { left: px(16.0), top: rc.bottom - px(32.0), right: rc.right - px(16.0), bottom: rc.bottom - px(8.0) };
                        DrawTextW(hdc, &mut hw, &mut hr, DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX);
                        SelectObject(hdc, old);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wp.0 as _);
                UI.with(|u| match u.borrow().as_ref() {
                    Some(u) => {
                        SetTextColor(hdc, cref(u.colors.fg));
                        SetBkColor(hdc, cref(u.colors.field));
                        LRESULT(u.field.0 as isize)
                    }
                    None => DefWindowProcW(hwnd, msg, wp, lp),
                })
            }
            WM_ACTIVATE if (wp.0 & 0xffff) != 0 => {
                if let Some(e) = UI.with(|u| u.borrow().as_ref().map(|u| u.edit)) {
                    let _ = SetFocus(Some(e));
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

