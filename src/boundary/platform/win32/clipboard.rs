//! Appunti di Windows: testo Unicode (`CF_UNICODETEXT`) e file (`CF_HDROP` più il formato
//! «Preferred DropEffect», lo stesso che usa Esplora risorse per copia e taglia).

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use std::path::PathBuf;
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::core::w;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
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

/// `CF_HDROP` (elenco di file).
const CF_HDROP: u32 = 15;

fn drop_effect_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

/// Copia `bytes` in memoria globale e la consegna agli appunti nel formato `fmt`.
unsafe fn put(fmt: u32, bytes: &[u8]) -> Option<()> {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let ptr = GlobalLock(mem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = GlobalUnlock(mem);
        if SetClipboardData(fmt, Some(HANDLE(mem.0))).is_err() {
            let _ = GlobalFree(Some(mem));
            return None;
        }
        Some(())
    }
}

/// Struttura `DROPFILES` (wide) seguita dai percorsi separati da NUL e dal NUL finale.
fn hdrop_bytes(paths: &[PathBuf]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&20u32.to_le_bytes()); // pFiles
    b.extend_from_slice(&[0u8; 8]); // pt
    b.extend_from_slice(&0u32.to_le_bytes()); // fNC
    b.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for p in paths {
        for u in p.to_string_lossy().encode_utf16().chain(Some(0)) {
            b.extend_from_slice(&u.to_le_bytes());
        }
    }
    b.extend_from_slice(&0u16.to_le_bytes());
    b
}

/// Percorsi di una `DROPFILES` in `bytes` (wide o ANSI).
fn parse_hdrop(bytes: &[u8]) -> Vec<PathBuf> {
    if bytes.len() < 20 {
        return Vec::new();
    }
    let off = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let wide = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) != 0;
    let data = bytes.get(off..).unwrap_or_default();
    let mut out = Vec::new();
    if wide {
        let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        for part in units.split(|&u| u == 0) {
            if part.is_empty() {
                break;
            }
            out.push(PathBuf::from(String::from_utf16_lossy(part)));
        }
    } else {
        for part in data.split(|&u| u == 0) {
            if part.is_empty() {
                break;
            }
            out.push(PathBuf::from(String::from_utf8_lossy(part).into_owned()));
        }
    }
    out
}

/// Mette `paths` negli appunti come file copiati (`cut` = false) o tagliati (`cut` = true).
pub fn set_files(paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    unsafe {
        if OpenClipboard(owner()).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            put(CF_HDROP, &hdrop_bytes(paths))?;
            let effect: u32 = if cut { 2 } else { 1 };
            put(drop_effect_format(), &effect.to_le_bytes())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

/// Ci sono file negli appunti?
pub fn has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP).is_ok() }
}

/// File negli appunti e se sono stati tagliati (`true`) o copiati.
pub fn get_files() -> Option<(Vec<PathBuf>, bool)> {
    if !has_files() {
        return None;
    }
    unsafe {
        OpenClipboard(None).ok()?;
        let res = (|| {
            let h = GetClipboardData(CF_HDROP).ok()?;
            let g = HGLOBAL(h.0);
            let size = GlobalSize(g);
            let ptr = GlobalLock(g) as *const u8;
            if ptr.is_null() {
                return None;
            }
            let paths = parse_hdrop(std::slice::from_raw_parts(ptr, size));
            let _ = GlobalUnlock(g);
            let mut cut = false;
            if let Ok(h) = GetClipboardData(drop_effect_format()) {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u32;
                if !p.is_null() {
                    cut = GlobalSize(g) >= 4 && p.read_unaligned() & 2 != 0;
                    let _ = GlobalUnlock(g);
                }
            }
            Some((paths, cut))
        })();
        let _ = CloseClipboard();
        res.filter(|(p, _)| !p.is_empty())
    }
}

/// `CF_DIB`: bitmap senza l'intestazione di file; Windows la ricava dagli altri formati.
const CF_DIB: u32 = 8;

/// Immagine negli appunti come file in memoria: il PNG, se chi l'ha copiata lo dà, altrimenti la
/// bitmap vestita da BMP.
pub fn get_image() -> Option<Vec<u8>> {
    if !open(None) {
        return None;
    }
    let image = unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        bytes_of(png).or_else(|| bytes_of(CF_DIB).and_then(|d| dib_to_bmp(&d)))
    };
    unsafe {
        let _ = CloseClipboard();
    }
    image
}

/// Byte del formato `format`, ad appunti già aperti.
unsafe fn bytes_of(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let h = GetClipboardData(format).ok()?;
        let g = HGLOBAL(h.0);
        let size = GlobalSize(g);
        let ptr = GlobalLock(g) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
        let _ = GlobalUnlock(g);
        Some(bytes)
    }
}

/// Aggiunge a un DIB i 14 byte dell'intestazione di un file BMP.
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = u32_at(0)? as usize;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let (compression, used) = (u32_at(16)?, u32_at(32)? as usize);
    let colors = if used == 0 && bits <= 8 { 1usize << bits } else { used.min(256) };
    // Con `BI_BITFIELDS` e l'intestazione corta le maschere stanno subito dopo.
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let pixels = header.checked_add(masks + colors * 4)?;
    if header < 40 || pixels > dib.len() {
        return None;
    }
    let mut out = Vec::with_capacity(14 + dib.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&u32::try_from(14 + dib.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&u32::try_from(14 + pixels).ok()?.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// Svuota gli appunti (dopo aver incollato file tagliati).
pub fn clear() {
    unsafe {
        if OpenClipboard(owner()).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_vestito_da_bmp() {
        let mut dib = vec![0u8; 40 + 12 + 4];
        dib[0] = 40;
        dib[14] = 32;
        dib[16] = 3;
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 14 + 52);
        assert_eq!(bmp.len(), 14 + dib.len());
        assert_eq!(dib_to_bmp(&dib[..20]), None);
    }

    #[test]
    fn hdrop_roundtrip() {
        let v = vec![PathBuf::from("C:\\a\\b.txt"), PathBuf::from("C:\\d\\è")];
        assert_eq!(parse_hdrop(&hdrop_bytes(&v)), v);
    }
}
