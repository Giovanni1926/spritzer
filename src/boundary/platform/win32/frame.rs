//! Cornice personalizzata della finestra principale (#103): la didascalia di Windows sparisce e
//! al suo posto l'app disegna la barra del titolo unica (icona, tab, pulsanti, controlli).
//!
//! - `WM_NCCALCSIZE` (con `wParam` TRUE) toglie solo la didascalia: i bordi laterali e quello in
//!   basso restano quelli di `DefWindowProc` (ridimensionamento, ombra e angoli di DWM). Da
//!   ingrandita la finestra esce dallo schermo dello spessore del bordo: la cima dell'area client
//!   scende di altrettanto, così la barra non viene tagliata (su ogni monitor e DPI).
//! - `WM_NCHITTEST` risponde con le [`TitleZones`] che l'app pubblica dopo ogni disegno
//!   (`HTTOP`, `HTCAPTION`, `HTSYSMENU`, `HTMINBUTTON`, `HTMAXBUTTON` per i layout di Snap di
//!   Windows 11, `HTCLOSE`, altrimenti `HTCLIENT`).
//! - Hover e pressione dei controlli arrivano come `WM_NCMOUSEMOVE`, `WM_NCLBUTTONDOWN` e
//!   `WM_NCLBUTTONUP`: si tengono qui ([`CaptionState`]) e li disegna l'app; il click si esegue
//!   con `WM_SYSCOMMAND`, così `DefWindowProc` non disegna i pulsanti classici sopra l'app.
//!
//! Le finestre secondarie (documenti staccati) tengono la cornice di Windows.

use crate::entity::titlebar::{CaptionBtn, CaptionState, TitleHit, TitleZones};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, ScreenToClient};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// Finestra con la cornice personalizzata (la principale), 0 se nessuna.
    static MAIN: Cell<isize> = const { Cell::new(0) };
    static ZONES: RefCell<TitleZones> = RefCell::new(TitleZones::default());
    static HOVER: Cell<Option<CaptionBtn>> = const { Cell::new(None) };
    static PRESSED: Cell<Option<CaptionBtn>> = const { Cell::new(None) };
    static ACTIVE: Cell<bool> = const { Cell::new(true) };
    /// `TrackMouseEvent(TME_NONCLIENT)` armato: arriverà `WM_NCMOUSELEAVE`.
    static NC_TRACK: Cell<bool> = const { Cell::new(false) };
}

/// Dà la cornice personalizzata a `hwnd` (la finestra principale, prima di mostrarla): Windows
/// ricalcola l'area client con `WM_NCCALCSIZE`.
pub(super) fn install(hwnd: HWND) {
    MAIN.with(|m| m.set(hwnd.0 as isize));
    let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: finestra appena creata, sul suo thread.
    let _ = unsafe { SetWindowPos(hwnd, None, 0, 0, 0, 0, flags) };
}

fn is_main(hwnd: HWND) -> bool {
    MAIN.with(|m| m.get()) == hwnd.0 as isize && hwnd.0 as isize != 0
}

/// Zone della barra pubblicate dall'app (DIP dell'area client). Ignorate per le finestre senza
/// cornice personalizzata.
pub(super) fn set_zones(hwnd: HWND, z: TitleZones) {
    if is_main(hwnd) {
        ZONES.with(|c| *c.borrow_mut() = z);
    }
}

/// Stato dei controlli della finestra da disegnare.
pub(super) fn state(hwnd: HWND) -> CaptionState {
    if !is_main(hwnd) {
        return CaptionState { active: true, ..Default::default() };
    }
    CaptionState {
        hover: HOVER.with(|h| h.get()),
        pressed: PRESSED.with(|p| p.get()),
        // SAFETY: interrogazione della finestra sul suo thread.
        maximized: unsafe { IsZoomed(hwnd) }.as_bool(),
        active: ACTIVE.with(|a| a.get()),
    }
}

fn invalidate(hwnd: HWND) {
    // SAFETY: finestra valida sul suo thread.
    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
}

fn set_hover(hwnd: HWND, b: Option<CaptionBtn>) {
    if HOVER.with(|h| h.replace(b)) != b {
        invalidate(hwnd);
    }
}

/// Spessore del bordo di ridimensionamento in pixel al DPI della finestra: di tanto la
/// finestra ingrandita esce dallo schermo.
fn frame_thickness(hwnd: HWND) -> i32 {
    // SAFETY: metriche di sistema, senza effetti.
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CYFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Controllo della finestra corrispondente a un codice `HT*`.
fn button_of(ht: u32) -> Option<CaptionBtn> {
    match ht {
        HTMINBUTTON => Some(CaptionBtn::Minimize),
        HTMAXBUTTON => Some(CaptionBtn::Maximize),
        HTCLOSE => Some(CaptionBtn::Close),
        _ => None,
    }
}

fn ht_of(hit: TitleHit) -> u32 {
    match hit {
        TitleHit::Client => HTCLIENT,
        TitleHit::Caption => HTCAPTION,
        TitleHit::SysMenu => HTSYSMENU,
        TitleHit::Top => HTTOP,
        TitleHit::Button(CaptionBtn::Minimize) => HTMINBUTTON,
        TitleHit::Button(CaptionBtn::Maximize) => HTMAXBUTTON,
        TitleHit::Button(CaptionBtn::Close) => HTCLOSE,
    }
}

/// Messaggi della cornice personalizzata: `Some` se gestiti del tutto qui, `None` per
/// proseguire col gestore normale (e `DefWindowProc`). Va chiamata prima di tutto, anche quando
/// il gestore dell'app non è ancora collegato (`WM_NCCALCSIZE` arriva alla creazione).
pub(super) fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if !is_main(hwnd) {
        return None;
    }
    // SAFETY: messaggi della finestra sul suo thread; i puntatori in `lp` sono quelli del
    // messaggio, validi durante la gestione.
    unsafe {
        match msg {
            WM_NCCALCSIZE if wp.0 != 0 => {
                let p = lp.0 as *mut NCCALCSIZE_PARAMS;
                let top = (*p).rgrc[0].top;
                let r = DefWindowProcW(hwnd, msg, wp, lp);
                if r.0 != 0 {
                    return Some(r);
                }
                // Solo la didascalia sparisce: lati e fondo restano quelli di DefWindowProc.
                (*p).rgrc[0].top = top + if IsZoomed(hwnd).as_bool() { frame_thickness(hwnd) } else { 0 };
                Some(LRESULT(0))
            }
            WM_NCHITTEST => {
                let r = DefWindowProcW(hwnd, msg, wp, lp);
                if r.0 as u32 != HTCLIENT {
                    return Some(r);
                }
                let mut pt = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: ((lp.0 >> 16) & 0xffff) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut pt);
                let k = 96.0 / (GetDpiForWindow(hwnd).max(1) as f32);
                let max = IsZoomed(hwnd).as_bool();
                let hit = ZONES.with(|z| z.borrow().hit(pt.x as f32 * k, pt.y as f32 * k, max));
                Some(LRESULT(ht_of(hit) as isize))
            }
            WM_NCMOUSEMOVE => {
                if !NC_TRACK.with(|t| t.replace(true)) {
                    let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut tme);
                }
                set_hover(hwnd, button_of(wp.0 as u32));
                None
            }
            WM_NCMOUSELEAVE => {
                NC_TRACK.with(|t| t.set(false));
                PRESSED.with(|p| p.set(None));
                set_hover(hwnd, None);
                invalidate(hwnd);
                None
            }
            WM_MOUSEMOVE => {
                // Dai controlli all'area dell'app: niente più hover sui controlli.
                set_hover(hwnd, None);
                None
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                let b = button_of(wp.0 as u32)?;
                PRESSED.with(|p| p.set(Some(b)));
                invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_NCLBUTTONUP => {
                let b = button_of(wp.0 as u32);
                let pressed = PRESSED.with(|p| p.replace(None));
                if pressed.is_some() {
                    invalidate(hwnd);
                }
                let b = b?;
                if pressed == Some(b) {
                    let cmd = match b {
                        CaptionBtn::Minimize => SC_MINIMIZE,
                        CaptionBtn::Maximize if IsZoomed(hwnd).as_bool() => SC_RESTORE,
                        CaptionBtn::Maximize => SC_MAXIMIZE,
                        CaptionBtn::Close => SC_CLOSE,
                    };
                    set_hover(hwnd, None);
                    let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
                }
                Some(LRESULT(0))
            }
            WM_NCACTIVATE => {
                // Finestra attiva o no: testo e glifi della barra cambiano tono.
                let active = wp.0 != 0;
                if ACTIVE.with(|a| a.replace(active)) != active {
                    invalidate(hwnd);
                }
                None
            }
            _ => None,
        }
    }
}
