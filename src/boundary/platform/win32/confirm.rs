//! Piccole finestre modali (conferme e messaggi) con i pulsanti disegnati dall'app, nei colori
//! del tema (niente MessageBox di Windows). Invio sceglie il pulsante selezionato, Esc annulla,
//! i tasti freccia/tab spostano la selezione, il tasto destro del mouse sceglie il pulsante
//! sotto il puntatore.
//!
//! - [`confirm`]: due pulsanti (Annulla e `confirm_label`), predefinito Annulla.
//! - [`message`]: messaggio con icona e da uno a tre pulsanti secondo [`MessageKind`].
//! - [`choose`]: domanda con da uno a tre pulsanti dalle etichette scelte dal chiamante.

use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, w};

use super::prompt::Colors;
use super::window::{Answer, MessageKind};

struct Ui {
    text: String,
    labels: Vec<String>,
    /// (glifo UTF-16, colore `0xRRGGBB`) dell'icona; `None` = niente icona.
    icon: Option<(u16, u32)>,
    colors: Colors,
    bg: HBRUSH,
    field: HBRUSH,
    accent: HBRUSH,
    icon_brush: HBRUSH,
    font: HFONT,
    icon_font: HFONT,
    scale: f32,
    buttons: Vec<RECT>,
    /// Pulsante scelto con la tastiera.
    sel: usize,
    hover: Option<usize>,
    tracking: bool,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// `Some(i)` = pulsante i scelto, `None` = annullato (Esc o chiusura).
    static DONE: Cell<Option<usize>> = const { Cell::new(None) };
}

fn cref(c: u32) -> COLORREF {
    COLORREF(((c >> 16) & 0xff) | (c & 0xff00) | ((c & 0xff) << 16))
}

fn is_dark(c: u32) -> bool {
    let (r, g, b) = ((c >> 16) & 0xff, (c >> 8) & 0xff, c & 0xff);
    (r * 299 + g * 587 + b * 114) / 1000 < 128
}

fn hit(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Chiede conferma con `text` su due pulsanti (Annulla e `confirm_label`).
/// `true` se l'utente conferma.
pub fn confirm(owner: HWND, title: &str, text: &str, confirm_label: &str, colors: Colors) -> bool {
    let labels = vec![crate::entity::i18n::tr("Annulla").to_string(), confirm_label.to_string()];
    run(owner, title, text, None, labels, 0, colors) == Some(1)
}

/// Messaggio modale nei colori del tema. `kind` sceglie icona e pulsanti.
pub fn message(owner: HWND, title: &str, text: &str, kind: MessageKind, colors: Colors) -> Answer {
    let i = crate::entity::i18n::tr;
    let (icon, labels, default) = match kind {
        MessageKind::Info => (Some(('i' as u16, colors.accent)), vec![i("OK").to_string()], 0),
        MessageKind::Warning => (Some(('!' as u16, colors.warn)), vec![i("OK").to_string()], 0),
        MessageKind::Error => (Some(('✕' as u16, colors.err)), vec![i("OK").to_string()], 0),
        MessageKind::YesNo => (Some(('?' as u16, colors.accent)), vec![i("Sì").to_string(), i("No").to_string()], 0),
        MessageKind::YesNoCancel => (Some(('?' as u16, colors.accent)), vec![i("Sì").to_string(), i("No").to_string(), i("Annulla").to_string()], 0),
    };
    let Some(i) = run(owner, title, text, icon, labels, default, colors) else {
        // Esc o chiusura: No per Sì/No, Annulla per Sì/No/Annulla, OK per i messaggi semplici.
        return match kind {
            MessageKind::YesNo => Answer::No,
            MessageKind::YesNoCancel => Answer::Cancel,
            _ => Answer::Ok,
        };
    };
    match i {
        0 => match kind {
            MessageKind::YesNo | MessageKind::YesNoCancel => Answer::Yes,
            _ => Answer::Ok,
        },
        1 => Answer::No,
        _ => Answer::Cancel,
    }
}

/// Domanda con i pulsanti `labels` scelti dal chiamante (da 1 a 3, il primo predefinito):
/// indice del pulsante scelto, `None` se annullata (Esc o chiusura).
pub fn choose(owner: HWND, title: &str, text: &str, labels: Vec<String>, colors: Colors) -> Option<usize> {
    run(owner, title, text, Some(('?' as u16, colors.accent)), labels, 0, colors)
}

/// Messaggio di errore con due pulsanti: OK e `action`. `true` se l'utente sceglie `action`.
pub fn message_action(owner: HWND, title: &str, text: &str, action: &str, colors: Colors) -> bool {
    let labels = vec![crate::entity::i18n::tr("OK").to_string(), action.to_string()];
    run(owner, title, text, Some(('✕' as u16, colors.err)), labels, 0, colors) == Some(1)
}

/// Finestra modale con `labels` pulsanti (da 1 a 3); ritorna l'indice scelto, `None` se annullata.
fn run(owner: HWND, title: &str, text: &str, icon: Option<(u16, u32)>, labels: Vec<String>, default: usize, colors: Colors) -> Option<usize> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("SpritzerConfirm"),
            ..Default::default()
        };
        // Una seconda registrazione fallisce senza danni.
        RegisterClassExW(&wc);

        let scale = GetDpiForWindow(owner).max(96) as f32 / 96.0;
        let px = |v: f32| (v * scale).round() as i32;
        let cw = px(460.0);

        let mut lf = LOGFONTW { lfHeight: -px(14.0), lfWeight: 400, lfQuality: CLEARTYPE_QUALITY, ..Default::default() };
        for (i, c) in "Segoe UI".encode_utf16().enumerate() {
            lf.lfFaceName[i] = c;
        }
        let font = CreateFontIndirectW(&lf);
        let icon_font = {
            let mut lf = LOGFONTW { lfHeight: -px(22.0), lfWeight: 700, lfQuality: CLEARTYPE_QUALITY, ..Default::default() };
            for (i, c) in "Segoe UI".encode_utf16().enumerate() {
                lf.lfFaceName[i] = c;
            }
            CreateFontIndirectW(&lf)
        };

        // Altezza del testo misurata nel font del dialogo; larghezza dei pulsanti dalle etichette.
        let text_x = px(18.0) + px(36.0) + px(12.0);
        let text_w = cw - text_x - px(18.0);
        let mut tr = RECT { left: 0, top: 0, right: text_w, bottom: 0 };
        let hdc = GetDC(Some(owner));
        let old = SelectObject(hdc, font.into());
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(hdc, &mut wide, &mut tr, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT);
        let mut widths: Vec<i32> = Vec::with_capacity(labels.len());
        for l in &labels {
            let mut w: Vec<u16> = l.encode_utf16().collect();
            let mut r = RECT::default();
            DrawTextW(hdc, &mut w, &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            widths.push((r.right - r.left + px(44.0)).clamp(px(80.0), px(132.0)));
        }
        SelectObject(hdc, old);
        let _ = ReleaseDC(Some(owner), hdc);
        let text_h = (tr.bottom - tr.top).clamp(px(24.0), px(320.0));

        let (bh, by) = (px(30.0), px(16.0) + text_h + px(14.0));
        let ch = by + bh + px(16.0);
        // Pulsanti in basso a destra, nell'ordine delle etichette.
        let mut buttons = Vec::with_capacity(labels.len());
        let mut right = cw - px(16.0);
        for bw in &widths {
            right -= bw;
            buttons.push(RECT { left: right, top: by, right: right + bw, bottom: by + bh });
            right -= px(8.0);
        }

        // Dimensione esterna per un'area client cw×ch.
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let mut frame = RECT { left: 0, top: 0, right: cw, bottom: ch };
        let _ = AdjustWindowRectEx(&mut frame, style, false, WS_EX_DLGMODALFRAME);
        let (ww, wh) = (frame.right - frame.left, frame.bottom - frame.top);
        let mut or = RECT::default();
        let _ = GetWindowRect(owner, &mut or);
        let x = or.left + ((or.right - or.left) - ww) / 2;
        let y = or.top + ((or.bottom - or.top) - wh) / 3;

        let hwnd = match CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            w!("SpritzerConfirm"),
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
        ) {
            Ok(h) => h,
            Err(_) => {
                let _ = DeleteObject(font.into());
                let _ = DeleteObject(icon_font.into());
                return None;
            }
        };
        let dark: i32 = is_dark(colors.bg) as i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as _, 4);

        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                text: text.to_string(),
                labels,
                icon,
                colors,
                bg: CreateSolidBrush(cref(colors.bg)),
                field: CreateSolidBrush(cref(colors.field)),
                accent: CreateSolidBrush(cref(colors.accent)),
                icon_brush: CreateSolidBrush(cref(icon.map_or(colors.accent, |(_, c)| c))),
                font,
                icon_font,
                scale,
                buttons,
                sel: default.min(2),
                hover: None,
                tracking: false,
            })
        });
        DONE.with(|d| d.set(None));

        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(Some(hwnd));

        let mut msg = MSG::default();
        while DONE.with(|d| d.get()).is_none() {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                // WM_QUIT: si annulla e lo si ripropone al ciclo principale.
                PostQuitMessage(msg.wParam.0 as i32);
                break;
            }
            if msg.message == WM_KEYDOWN && msg.hwnd == hwnd {
                match msg.wParam.0 as u16 {
                    vk if vk == VK_RETURN.0 => {
                        DONE.with(|d| d.set(UI.with(|u| u.borrow().as_ref().map(|u| u.sel))));
                        continue;
                    }
                    vk if vk == VK_ESCAPE.0 => {
                        DONE.with(|d| d.set(None));
                        continue;
                    }
                    vk if vk == VK_LEFT.0 || vk == VK_RIGHT.0 || vk == VK_TAB.0 => {
                        UI.with(|u| {
                            if let Some(u) = u.borrow_mut().as_mut() {
                                u.sel = (u.sel + 1) % u.buttons.len().max(1);
                                u.hover = None;
                            }
                        });
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        continue;
                    }
                    _ => {}
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let chosen = DONE.with(|d| d.get());
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
        if let Some(u) = UI.with(|u| u.borrow_mut().take()) {
            let _ = DeleteObject(u.bg.into());
            let _ = DeleteObject(u.field.into());
            let _ = DeleteObject(u.accent.into());
            let _ = DeleteObject(u.icon_brush.into());
            let _ = DeleteObject(u.font.into());
            let _ = DeleteObject(u.icon_font.into());
        }
        let _ = SetForegroundWindow(owner);
        let _ = SetFocus(Some(owner));
        chosen
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE | WM_NCDESTROY => {
                DONE.with(|d| d.set(None));
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                UI.with(|cell| {
                    let Ok(u) = cell.try_borrow() else { return };
                    let Some(u) = u.as_ref() else { return };
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    FillRect(hdc, &rc, u.bg);
                    let px = |v: f32| (v * u.scale).round() as i32;

                    let old = SelectObject(hdc, u.font.into());
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, cref(u.colors.fg));
                    let text_x = px(18.0) + px(36.0) + px(12.0);
                    let mut text: Vec<u16> = u.text.encode_utf16().collect();
                    let mut tr = RECT { left: text_x, top: px(14.0), right: rc.right - px(18.0), bottom: u.buttons[0].top - px(12.0) };
                    DrawTextW(hdc, &mut text, &mut tr, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);

                    // Icona: cerchio colorato con il glifo dentro.
                    if let Some((glyph, _)) = u.icon {
                        let ir = RECT { left: px(18.0), top: px(16.0), right: px(18.0) + px(36.0), bottom: px(16.0) + px(36.0) };
                        let brush = SelectObject(hdc, u.icon_brush.into());
                        let _ = Ellipse(hdc, ir.left, ir.top, ir.right, ir.bottom);
                        SelectObject(hdc, brush);
                        let oldf = SelectObject(hdc, u.icon_font.into());
                        SetBkMode(hdc, TRANSPARENT);
                        SetTextColor(hdc, cref(u.colors.bg));
                        let mut g: Vec<u16> = vec![glyph];
                        let mut gr = RECT { left: ir.left, top: ir.top, right: ir.right, bottom: ir.bottom };
                        DrawTextW(hdc, &mut g, &mut gr, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                        SelectObject(hdc, oldf);
                    }

                    for (i, r) in u.buttons.iter().enumerate() {
                        let active = u.hover.map_or(u.sel == i, |h| h == i);
                        FillRect(hdc, r, if active { u.accent } else { u.field });
                        SetTextColor(hdc, cref(if active { u.colors.bg } else { u.colors.fg }));
                        let mut label: Vec<u16> = u.labels[i].encode_utf16().collect();
                        let mut lr = *r;
                        DrawTextW(hdc, &mut label, &mut lr, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                    }
                    SelectObject(hdc, old);
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = (lp.0 & 0xffff) as i16 as i32;
                let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
                let mut redraw = false;
                UI.with(|cell| {
                    let Ok(mut b) = cell.try_borrow_mut() else { return };
                    let Some(u) = b.as_mut() else { return };
                    let h = u.buttons.iter().position(|r| hit(*r, x, y));
                    if h != u.hover {
                        u.hover = h;
                        redraw = true;
                    }
                    if !u.tracking {
                        u.tracking = true;
                        let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                });
                if redraw {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                UI.with(|cell| {
                    if let Some(u) = cell.borrow_mut().as_mut() {
                        u.hover = None;
                        u.tracking = false;
                    }
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let x = (lp.0 & 0xffff) as i16 as i32;
                let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
                let choice = UI.with(|u| u.borrow().as_ref().and_then(|u| u.buttons.iter().position(|r| hit(*r, x, y))));
                if let Some(i) = choice {
                    DONE.with(|d| d.set(Some(i)));
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if lp.0 as u32 & 0xffff == HTCLIENT {
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let _ = ScreenToClient(hwnd, &mut p);
                    let over = UI.with(|u| u.borrow().as_ref().is_some_and(|u| u.buttons.iter().any(|r| hit(*r, p.x, p.y))));
                    let cursor = LoadCursorW(None, if over { IDC_HAND } else { IDC_ARROW }).unwrap_or_default();
                    SetCursor(Some(cursor));
                    return LRESULT(1);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ACTIVATE if (wp.0 & 0xffff) != 0 => {
                let _ = SetFocus(Some(hwnd));
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
