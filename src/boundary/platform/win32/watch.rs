//! Osservatore di una cartella (e delle sue sottocartelle): `ReadDirectoryChangesW` in I/O
//! sovrapposto su un thread dedicato, fermato da un evento. Riporta i percorsi creati,
//! eliminati o rinominati (non le modifiche al contenuto dei file: all'albero non servono).

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_INFORMATION, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    ReadDirectoryChangesW,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, PCWSTR};

/// Dimensione del buffer delle notifiche (oltre, il sistema segnala «troppe modifiche»).
const BUF_BYTES: usize = 64 * 1024;

/// Cartella osservata: il thread si ferma quando l'oggetto viene distrutto.
pub struct Watch {
    stop: isize,
    thread: Option<JoinHandle<()>>,
}

/// Osserva `dir` e le sue sottocartelle. `on_change` riceve, per ogni lotto, i percorsi
/// toccati; `None` quando le notifiche sono andate perse (buffer pieno): va riletto tutto.
/// `None` se la cartella non si può aprire.
pub fn watch(dir: &Path, mut on_change: Box<dyn FnMut(Option<Vec<PathBuf>>) + Send>) -> Option<Watch> {
    let root = dir.to_path_buf();
    // SAFETY: chiamate Win32 con argomenti validi; gli handle si chiudono nel thread o in Drop.
    let (handle, stop, event) = unsafe {
        let handle = CreateFileW(
            &HSTRING::from(dir.as_os_str()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
        .ok()?;
        let Ok(stop) = CreateEventW(None, true, false, PCWSTR::null()) else {
            let _ = CloseHandle(handle);
            return None;
        };
        let Ok(event) = CreateEventW(None, true, false, PCWSTR::null()) else {
            let _ = CloseHandle(handle);
            let _ = CloseHandle(stop);
            return None;
        };
        (handle.0 as isize, stop.0 as isize, event.0 as isize)
    };
    // La prima lettura parte qui, prima di restituire: le modifiche fatte subito dopo
    // `watch` non vanno perse. Buffer e OVERLAPPED stanno sul heap (indirizzi stabili) e
    // passano al thread.
    let mut io = Box::new(Io { buf: vec![0u32; BUF_BYTES / 4], ov: OVERLAPPED::default() });
    let armed = arm(HANDLE(handle as _), HANDLE(event as _), &mut io);
    let thread = armed.then(|| {
        std::thread::Builder::new()
            .name("fswatch".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                let (handle, stop, event) = (HANDLE(handle as _), HANDLE(stop as _), HANDLE(event as _));
                let mut io = io;
                loop {
                    let woke = unsafe { WaitForMultipleObjects(&[event, stop], false, INFINITE) };
                    let mut bytes = 0u32;
                    if woke != WAIT_OBJECT_0 {
                        // Stop (o errore): si annulla la lettura e si attende che il sistema lasci il buffer.
                        unsafe {
                            let _ = CancelIoEx(handle, Some(&io.ov));
                            let _ = GetOverlappedResult(handle, &io.ov, &mut bytes, true);
                        }
                        break;
                    }
                    if unsafe { GetOverlappedResult(handle, &io.ov, &mut bytes, false) }.is_err() {
                        break;
                    }
                    let batch = (bytes > 0).then(|| parse(&io.buf, bytes as usize, &root));
                    // Si riarma prima di consegnare, per non perdere le modifiche nel frattempo.
                    let again = arm(handle, event, &mut io);
                    on_change(batch);
                    if !again {
                        break;
                    }
                }
                unsafe {
                    let _ = CloseHandle(handle);
                    let _ = CloseHandle(event);
                }
            })
            .ok()
    });
    let thread = thread.flatten();
    if thread.is_none() {
        // SAFETY: il thread non è partito: si annulla l'eventuale lettura e si chiudono gli handle.
        unsafe {
            let _ = CancelIoEx(HANDLE(handle as _), None);
            let _ = CloseHandle(HANDLE(handle as _));
            let _ = CloseHandle(HANDLE(event as _));
            let _ = CloseHandle(HANDLE(stop as _));
        }
        return None;
    }
    Some(Watch { stop, thread })
}

/// Buffer delle notifiche e stato dell'operazione sovrapposta di una lettura.
struct Io {
    buf: Vec<u32>,
    ov: OVERLAPPED,
}

// SAFETY: `Io` passa al thread di lavoro una volta sola e da lì non si sposta più.
unsafe impl Send for Io {}

/// Avvia una lettura delle modifiche (sovrapposta, completata da `event`). Falso se fallisce.
fn arm(handle: HANDLE, event: HANDLE, io: &mut Io) -> bool {
    io.ov = OVERLAPPED { hEvent: event, ..Default::default() };
    // SAFETY: evento valido finché vive il thread.
    unsafe {
        let _ = ResetEvent(event);
    }
    // SAFETY: buffer e OVERLAPPED vivono nel Box fino al completamento o all'annullamento
    // dell'operazione (si attende sempre GetOverlappedResult prima di riusarli).
    unsafe {
        ReadDirectoryChangesW(
            handle,
            io.buf.as_mut_ptr().cast(),
            BUF_BYTES as u32,
            true,
            FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
            None,
            Some(&mut io.ov),
            None,
        )
    }
    .is_ok()
}

/// Percorsi del lotto di notifiche lungo `len` byte.
fn parse(buf: &[u32], len: usize, root: &Path) -> Vec<PathBuf> {
    let base = buf.as_ptr().cast::<u8>();
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + std::mem::size_of::<FILE_NOTIFY_INFORMATION>() <= len {
        // SAFETY: `off` resta dentro i `len` byte scritti dal sistema, allineato a 4 byte.
        let info = unsafe { &*base.add(off).cast::<FILE_NOTIFY_INFORMATION>() };
        let chars = info.FileNameLength as usize / 2;
        let name = unsafe { std::slice::from_raw_parts(info.FileName.as_ptr(), chars) };
        out.push(root.join(String::from_utf16_lossy(name)));
        if info.NextEntryOffset == 0 {
            break;
        }
        off += info.NextEntryOffset as usize;
    }
    out
}

impl Drop for Watch {
    fn drop(&mut self) {
        let stop = HANDLE(self.stop as _);
        // SAFETY: l'evento resta valido finché il thread non è terminato.
        unsafe {
            let _ = SetEvent(stop);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = CloseHandle(stop);
        }
    }
}
