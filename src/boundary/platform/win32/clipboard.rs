//! Appunti di Windows (testo Unicode, `CF_UNICODETEXT`).

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;

/// Finestra principale, proprietaria degli appunti quando l'app li scrive (0 = nessuna).
static OWNER: AtomicIsize = AtomicIsize::new(0);

pub(super) fn set_owner(hwnd: HWND) {
    OWNER.store(hwnd.0 as isize, Ordering::Relaxed);
}

fn owner() -> Option<HWND> {
    match OWNER.load(Ordering::Relaxed) {
        0 => None,
        h => Some(HWND(h as _)),
    }
}

/// Apre gli appunti riprovando per un attimo: altre applicazioni (gestori di appunti, cronologia
/// di Windows, OneDrive, agenti aziendali) li tengono aperti per pochi millisecondi dopo ogni
/// modifica e un solo tentativo fallirebbe in silenzio.
fn open(owner: Option<HWND>) -> bool {
    for attempt in 0..10 {
        // SAFETY: nessun puntatore passato; `owner` è la finestra principale o nulla.
        if unsafe { OpenClipboard(owner) }.is_ok() {
            return true;
        }
        if attempt < 9 {
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    false
}

/// Testo negli appunti, se ce n'è.
pub fn get_text() -> Option<String> {
    unsafe {
        if !open(None) {
            return None;
        }
        let text = (|| {
            let h: HANDLE = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let g = HGLOBAL(h.0);
            let ptr = GlobalLock(g) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        text
    }
}

/// Mette `text` negli appunti. False se gli appunti non sono disponibili.
pub fn set_text(text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if !open(owner()) {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            let mem = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).ok()?;
            let ptr = GlobalLock(mem) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(Some(mem));
                return None;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(mem);
            // Riuscita: la memoria passa al sistema.
            if SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(mem.0))).is_err() {
                let _ = GlobalFree(Some(mem));
                return None;
            }
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}
