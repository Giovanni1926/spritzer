//! Sentinella della finestra principale: un thread chiede ogni mezzo secondo alla finestra se
//! risponde (un `WM_NULL` con scadenza, lo stesso criterio con cui Windows scrive «Non
//! risponde»). Se la risposta non arriva entro [`LIMIT`], scrive in
//! `%LOCALAPPDATA%\spritzer\ui-stalls.log` quale messaggio era in gestione e, quando la finestra
//! riparte, quanto è durato il blocco.
//!
//! Serve a trovare il lavoro lungo rimasto sul thread dell'interfaccia: lì non deve restare
//! nulla che aspetti il disco, la rete o un altro processo.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SMTO_NORMAL, SendMessageTimeoutW, WM_NULL};

/// Attesa oltre la quale la finestra si considera ferma.
const LIMIT: Duration = Duration::from_millis(1000);
/// Pausa fra un controllo e l'altro.
const PERIOD: Duration = Duration::from_millis(500);
/// Oltre questa grandezza il registro riparte da capo.
const MAX_LOG: u64 = 256 * 1024;

/// Messaggio in gestione sul thread dell'interfaccia: codice nei 32 bit alti, `wParam` (id del
/// timer, tipo di risveglio, tasto) nei bassi; 0 = in attesa di messaggi.
static DOING: AtomicU64 = AtomicU64::new(0);

/// Comincia la gestione di un messaggio: restituisce quello in corso prima (gestione annidata
/// nei cicli modali), da ridare a [`leave`].
pub(super) fn enter(msg: u32, wp: usize) -> u64 {
    DOING.swap(((msg as u64) << 32) | (wp as u64 & 0xffff_ffff), Ordering::Relaxed)
}

pub(super) fn leave(prev: u64) {
    DOING.store(prev, Ordering::Relaxed);
}

/// Avvia la sentinella della finestra `hwnd`; `name` dà un nome leggibile a (messaggio, wParam).
/// Finisce da sola quando la finestra non esiste più.
pub(super) fn start(hwnd: HWND, name: fn(u32, usize) -> String) {
    let raw = hwnd.0 as isize;
    let Some(log) = log_path() else { return };
    let _ = std::thread::Builder::new().name("ui-watch".into()).spawn(move || watch(raw, &log, name));
}

fn log_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("spritzer").join("ui-stalls.log"))
}

fn answers(raw: isize) -> bool {
    // SAFETY: messaggio senza dati mandato a una finestra di questo processo; con la scadenza la
    // chiamata torna anche se il thread della finestra non legge i messaggi.
    unsafe { SendMessageTimeoutW(HWND(raw as _), WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, LIMIT.as_millis() as u32, None).0 != 0 }
}

fn alive(raw: isize) -> bool {
    // SAFETY: sola interrogazione dell'handle.
    unsafe { IsWindow(Some(HWND(raw as _))).as_bool() }
}

fn watch(raw: isize, log: &std::path::Path, name: fn(u32, usize) -> String) {
    loop {
        std::thread::sleep(PERIOD);
        if !alive(raw) {
            return;
        }
        let start = Instant::now();
        if answers(raw) {
            continue;
        }
        if !alive(raw) {
            return;
        }
        let doing = DOING.load(Ordering::Relaxed);
        let what = if doing == 0 { "fuori dalla gestione dei messaggi".to_string() } else { name((doing >> 32) as u32, (doing & 0xffff_ffff) as usize) };
        append(log, &format!("ferma da più di {} ms durante: {what}", LIMIT.as_millis()));
        while alive(raw) && !answers(raw) {
            std::thread::sleep(Duration::from_millis(100));
        }
        append(log, &format!("ripartita dopo {:.1} s (era: {what})", start.elapsed().as_secs_f32()));
    }
}

/// Aggiunge una riga con l'ora (secondi Unix) al registro; se è troppo grande lo ricomincia.
fn append(log: &std::path::Path, line: &str) {
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let big = std::fs::metadata(log).is_ok_and(|m| m.len() > MAX_LOG);
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!big).write(true).truncate(big).open(log) else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let _ = writeln!(f, "{now} pid {} {line}", std::process::id());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Il messaggio in gestione si impila: all'uscita torna quello di prima.
    #[test]
    fn nested_messages_restore_the_outer_one() {
        let outer = enter(0x0113, 7);
        let inner = enter(0x000f, 0);
        assert_eq!(inner, (0x0113u64 << 32) | 7);
        leave(inner);
        assert_eq!(DOING.load(Ordering::Relaxed), (0x0113u64 << 32) | 7);
        leave(outer);
    }

    #[test]
    fn log_lines_are_appended() {
        let dir = std::env::temp_dir().join(format!("spritzer-stall-{}", std::process::id()));
        let log = dir.join("ui-stalls.log");
        let _ = std::fs::remove_dir_all(&dir);
        append(&log, "prima");
        append(&log, "seconda");
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("prima") && lines[1].ends_with("seconda"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
