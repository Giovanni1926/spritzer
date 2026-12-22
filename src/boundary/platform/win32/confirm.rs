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
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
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

/// Stato della finestra modale: aperta (il ciclo dei messaggi continua), annullata (X, Alt+F4,
/// Esc, WM_QUIT) o con un pulsante scelto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Open,
    Cancelled,
    Chosen(usize),
}

impl Outcome {
    /// Indice del pulsante scelto, `None` se la finestra è ancora aperta o è stata annullata.
    fn chosen(self) -> Option<usize> {
        match self {
            Outcome::Chosen(i) => Some(i),
            Outcome::Open | Outcome::Cancelled => None,
        }
    }
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    static DONE: Cell<Outcome> = const { Cell::new(Outcome::Open) };
}

/// Esito di un messaggio: l'annullamento (X, Alt+F4, Esc, WM_QUIT) vale No per Sì/No, Annulla
/// per Sì/No/Annulla, OK per i messaggi con il solo OK.
fn message_answer(kind: MessageKind, outcome: Outcome) -> Answer {
    match outcome {
        Outcome::Chosen(0) => match kind {
            MessageKind::YesNo | MessageKind::YesNoCancel => Answer::Yes,
            _ => Answer::Ok,
        },
        Outcome::Chosen(1) => Answer::No,
        Outcome::Chosen(_) => Answer::Cancel,
        Outcome::Open | Outcome::Cancelled => match kind {
            MessageKind::YesNo => Answer::No,
            MessageKind::YesNoCancel => Answer::Cancel,
            _ => Answer::Ok,
        },
    }
}

fn cref(c: u32) -> COLORREF {
    COLORREF(((c >> 16) & 0xff) | (c & 0xff00) | ((c & 0xff) << 16))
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
    let outcome = match run(owner, title, text, icon, labels, default, colors) {
        Some(i) => Outcome::Chosen(i),
        None => Outcome::Cancelled,
    };
    message_answer(kind, outcome)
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
        super::prompt::style_dialog(hwnd, &colors);
        let button_count = buttons.len();

        UI.with(|u| {
            *u.borrow_mut() = Some(Ui {
                text: text.to_string(),
                labels,
                icon,
                colors,
                bg: CreateSolidBrush(cref(colors.bg)),
                icon_brush: CreateSolidBrush(cref(icon.map_or(colors.accent, |(_, c)| c))),
                font,
                icon_font,
                scale,
                buttons,
                sel: default.min(button_count.saturating_sub(1)),
                hover: None,
                tracking: false,
            })
        });
        DONE.with(|d| d.set(Outcome::Open));

        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        // La finestra è attiva e in primo piano: la X della barra del titolo si evidenzia.
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));

        let mut msg = MSG::default();
        while DONE.with(|d| d.get()) == Outcome::Open {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                // WM_QUIT (o errore): si annulla e lo si ripropone al ciclo principale.
                if r.0 == 0 {
                    PostQuitMessage(msg.wParam.0 as i32);
                }
                DONE.with(|d| d.set(Outcome::Cancelled));
                break;
            }
            if msg.message == WM_KEYDOWN && msg.hwnd == hwnd {
                match msg.wParam.0 as u16 {
                    vk if vk == VK_RETURN.0 => {
                        let chosen = UI.with(|u| u.borrow().as_ref().map_or(0, |u| u.sel));
                        DONE.with(|d| d.set(Outcome::Chosen(chosen)));
                        continue;
                    }
                    vk if vk == VK_ESCAPE.0 => {
                        DONE.with(|d| d.set(Outcome::Cancelled));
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

        let outcome = DONE.with(|d| d.get());
        let _ = EnableWindow(owner, true);
        let _ = DestroyWindow(hwnd);
        if let Some(u) = UI.with(|u| u.borrow_mut().take()) {
            let _ = DeleteObject(u.bg.into());
            let _ = DeleteObject(u.icon_brush.into());
            let _ = DeleteObject(u.font.into());
            let _ = DeleteObject(u.icon_font.into());
        }
        // Spritzer torna attivo, in primo piano e con il focus.
        let _ = SetForegroundWindow(owner);
        let _ = SetFocus(Some(owner));
        outcome.chosen()
    }
}

extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE => {
                DONE.with(|d| d.set(Outcome::Cancelled));
                LRESULT(0)
            }
            WM_NCDESTROY => {
                DONE.with(|d| {
                    if d.get() == Outcome::Open {
                        d.set(Outcome::Cancelled);
                    }
                });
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
                        // Pulsanti con raggio 4 e bordo `borderStrong`; quello attivo in `accent`.
                        let (fill, border) = if active { (u.colors.accent, u.colors.accent) } else { (u.colors.field, super::prompt::border_strong(&u.colors)) };
                        super::prompt::round_box(hdc, r, px(4.0), fill, border);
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
                        // `TME_NONCLIENT` insieme a `TME_LEAVE`: la richiesta di uscita dal
                        // client non annulla il tracciamento della barra del titolo (la X).
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE | TME_NONCLIENT,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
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
                    DONE.with(|d| d.set(Outcome::Chosen(i)));
                }
                LRESULT(0)
            }
            WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
                // Il mouse è sulla barra del titolo o ne esce: nessun pulsante del dialogo è
                // sotto il puntatore; la barra del titolo resta gestita da DefWindowProc.
                let mut redraw = false;
                UI.with(|cell| {
                    if let Ok(mut b) = cell.try_borrow_mut() {
                        if let Some(u) = b.as_mut() {
                            if msg == WM_NCMOUSELEAVE {
                                u.tracking = false;
                            }
                            if u.hover.is_some() {
                                u.hover = None;
                                redraw = true;
                            }
                        }
                    }
                });
                if redraw {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                DefWindowProcW(hwnd, msg, wp, lp)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boundary::platform::win32::window::{Answer, MessageKind};

    #[test]
    fn annullata_diversa_da_aperta() {
        assert_ne!(Outcome::Open, Outcome::Cancelled);
        assert_eq!(Outcome::Open.chosen(), None);
        assert_eq!(Outcome::Cancelled.chosen(), None);
        assert_eq!(Outcome::Chosen(1).chosen(), Some(1));
        // Annullare non vale mai come conferma (confirm e message_action confrontano == Some(1)).
        assert_ne!(Outcome::Cancelled.chosen(), Some(1));
    }

    #[test]
    fn message_annullato_secondo_il_tipo() {
        assert_eq!(message_answer(MessageKind::Info, Outcome::Cancelled), Answer::Ok);
        assert_eq!(message_answer(MessageKind::Warning, Outcome::Cancelled), Answer::Ok);
        assert_eq!(message_answer(MessageKind::Error, Outcome::Cancelled), Answer::Ok);
        assert_eq!(message_answer(MessageKind::YesNo, Outcome::Cancelled), Answer::No);
        assert_eq!(message_answer(MessageKind::YesNoCancel, Outcome::Cancelled), Answer::Cancel);
    }

    #[test]
    fn message_scelto_secondo_il_tipo() {
        assert_eq!(message_answer(MessageKind::Info, Outcome::Chosen(0)), Answer::Ok);
        assert_eq!(message_answer(MessageKind::Warning, Outcome::Chosen(0)), Answer::Ok);
        assert_eq!(message_answer(MessageKind::Error, Outcome::Chosen(0)), Answer::Ok);
        assert_eq!(message_answer(MessageKind::YesNo, Outcome::Chosen(0)), Answer::Yes);
        assert_eq!(message_answer(MessageKind::YesNo, Outcome::Chosen(1)), Answer::No);
        assert_eq!(message_answer(MessageKind::YesNoCancel, Outcome::Chosen(0)), Answer::Yes);
        assert_eq!(message_answer(MessageKind::YesNoCancel, Outcome::Chosen(1)), Answer::No);
        assert_eq!(message_answer(MessageKind::YesNoCancel, Outcome::Chosen(2)), Answer::Cancel);
    }
}
