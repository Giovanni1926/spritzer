//! Osservatore di una cartella (e delle sue sottocartelle): `ReadDirectoryChangesW` in I/O
//! sovrapposto su un thread dedicato, fermato da un evento. Riporta i percorsi creati,
//! eliminati o rinominati (non le modifiche al contenuto dei file: all'albero non servono).
//! Avvio e arresto non aspettano nulla: la cartella si apre nel thread (su una condivisione non
//! raggiungibile ci vogliono secondi) e chi smette di osservare non attende che finisca.

use std::path::{Path, PathBuf};
use std::sync::Arc;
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

/// Evento di stop: lo tengono [`Watch`] e il thread, e l'handle si chiude con l'ultimo dei due.
struct Stop(isize);

impl Stop {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as _)
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        // SAFETY: nessun altro ha più l'handle.
        unsafe {
            let _ = CloseHandle(self.handle());
        }
    }
}

/// Cartella osservata: il thread si ferma quando l'oggetto viene distrutto.
pub struct Watch {
    stop: Arc<Stop>,
}

/// Osserva `dir` e le sue sottocartelle. `on_change` riceve, per ogni lotto, i percorsi
/// toccati; `None` quando le notifiche sono andate perse (buffer pieno): va riletto tutto.
/// Torna subito: la cartella la apre il thread, e se non ci riesce non arriva nessuna notifica.
/// Dopo la distruzione di [`Watch`] può arrivare ancora il lotto che era in consegna.
/// `None` se non si può avviare il thread.
pub fn watch(dir: &Path, on_change: Box<dyn FnMut(Option<Vec<PathBuf>>) + Send>) -> Option<Watch> {
    let root = dir.to_path_buf();
    // SAFETY: evento anonimo; l'handle lo chiude `Stop`.
    let stop = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?;
    let stop = Arc::new(Stop(stop.0 as isize));
    let seen = stop.clone();
    std::thread::Builder::new().name("fswatch".into()).stack_size(64 * 1024).spawn(move || run(&root, &seen, on_change)).ok()?;
    Some(Watch { stop })
}

/// Corpo del thread: apre la cartella e consegna i lotti finché non arriva lo stop.
fn run(root: &Path, stop: &Stop, mut on_change: Box<dyn FnMut(Option<Vec<PathBuf>>) + Send>) {
    // SAFETY: chiamate Win32 con argomenti validi; gli handle si chiudono in fondo.
    let (handle, event) = unsafe {
        let Ok(handle) = CreateFileW(
            &HSTRING::from(root.as_os_str()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        ) else {
            return;
        };
        let Ok(event) = CreateEventW(None, true, false, PCWSTR::null()) else {
            let _ = CloseHandle(handle);
            return;
        };
        (handle, event)
    };
    // Buffer e OVERLAPPED stanno sul heap (indirizzi stabili).
    let mut io = Box::new(Io { buf: vec![0u32; BUF_BYTES / 4], ov: OVERLAPPED::default() });
    let mut armed = arm(handle, event, &mut io);
    while armed {
        // Lo stop per primo: con notifiche continue l'altro evento sarebbe sempre pronto.
        let woke = unsafe { WaitForMultipleObjects(&[stop.handle(), event], false, INFINITE) };
        let mut bytes = 0u32;
        if woke.0 != WAIT_OBJECT_0.0 + 1 {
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
        let batch = (bytes > 0).then(|| parse(&io.buf, bytes as usize, root));
        // Si riarma prima di consegnare, per non perdere le modifiche nel frattempo.
        armed = arm(handle, event, &mut io);
        on_change(batch);
    }
    unsafe {
        let _ = CloseHandle(handle);
        let _ = CloseHandle(event);
    }
}

/// Buffer delle notifiche e stato dell'operazione sovrapposta di una lettura.
struct Io {
    buf: Vec<u32>,
    ov: OVERLAPPED,
}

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
        // SAFETY: l'evento resta valido finché esiste `self.stop`. Il thread finisce da solo.
        unsafe {
            let _ = SetEvent(self.stop.handle());
        }
    }
}
