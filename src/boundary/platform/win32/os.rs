//! Servizi del sistema operativo usati fuori dalla finestra: processi senza console, fuso
//! orario, registro (distribuzioni WSL), messaggio di errore fatale e canale degli hook.

use std::process::Command;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetClassNameW, GetWindowThreadProcessId, IsWindow, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_COPYDATA,
};
use windows::core::{HSTRING, w};

/// Il processo figlio parte senza aprire una finestra di console.
pub fn no_console(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// Il processo figlio è staccato dalla console di chi lo avvia (sopravvive alla sua chiusura).
pub fn detached(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
}

/// Aggiunge a `cmd` un argomento grezzo, senza le virgolette automatiche di `Command::arg`
/// (serve per la riga di comando di `cmd.exe /s /c`).
pub fn raw_arg<'a>(cmd: &'a mut Command, arg: &str) -> &'a mut Command {
    use std::os::windows::process::CommandExt;
    cmd.raw_arg(arg)
}

/// Il processo figlio apre una sua finestra di console (visibile all'utente).
pub fn new_console(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    cmd.creation_flags(CREATE_NEW_CONSOLE)
}

/// Scarto del fuso locale da UTC in secondi (ora legale compresa), al momento della chiamata.
pub fn local_offset() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tz = TIME_ZONE_INFORMATION::default();
    let id = unsafe { GetTimeZoneInformation(&mut tz) };
    if id == u32::MAX {
        return 0;
    }
    let bias = tz.Bias + if id == 2 { tz.DaylightBias } else { tz.StandardBias };
    -(bias as i64) * 60
}

/// Distribuzioni WSL registrate per l'utente: (GUID, nome) e GUID della predefinita.
pub fn wsl_distros() -> (Vec<(String, String)>, Option<String>) {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    use windows::core::{PCWSTR, PWSTR};
    let read_sz = |key: HKEY, sub: PCWSTR, value: PCWSTR| -> Option<String> {
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        let r = unsafe { RegGetValueW(key, sub, value, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut len)) };
        if r.is_err() {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
    };
    let mut key = HKEY::default();
    let r = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss"), None, KEY_READ, &mut key) };
    if r.is_err() {
        return (Vec::new(), None);
    }
    let default = read_sz(key, PCWSTR::null(), w!("DefaultDistribution"));
    let mut entries = Vec::new();
    for i in 0.. {
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        let r = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
        if r.is_err() {
            break;
        }
        let guid = String::from_utf16_lossy(&name[..len as usize]);
        let sub: Vec<u16> = guid.encode_utf16().chain(Some(0)).collect();
        if let Some(dn) = read_sz(key, PCWSTR(sub.as_ptr()), w!("DistributionName")) {
            entries.push((guid, dn));
        }
    }
    let _ = unsafe { RegCloseKey(key) };
    (entries, default)
}

/// Processo in esecuzione: pid, pid del genitore, nome dell'eseguibile e riga di comando
/// (vuota se non è leggibile).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
    pub cmdline: String,
}

/// Elenco dei processi con pid, genitore e nome dell'eseguibile.
fn process_entries() -> Vec<ProcessInfo> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let mut pairs = Vec::new();
    // SAFETY: snapshot di sola lettura, chiuso prima di uscire.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Vec::new() };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let name = String::from_utf16_lossy(&e.szExeFile).trim_end_matches('\0').to_string();
            pairs.push(ProcessInfo { pid: e.th32ProcessID, parent: e.th32ParentProcessID, name, cmdline: String::new() });
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    pairs
}

/// Coppie (pid, genitore) dei processi in esecuzione; vuoto se l'elenco non è leggibile.
fn process_pairs() -> Vec<(u32, u32)> {
    process_entries().into_iter().map(|p| (p.pid, p.parent)).collect()
}

/// L'unità `letter` è una condivisione di rete collegata a una lettera.
pub fn network_drive(letter: u8) -> bool {
    let root = windows::core::HSTRING::from(format!("{}:\\", letter as char));
    // 4 = DRIVE_REMOTE. SAFETY: `root` è una stringa terminata che vive per tutta la chiamata.
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&root) == 4 }
}

/// Pid dei processi in esecuzione (vuoto se l'elenco non è leggibile).
pub fn running_pids() -> std::collections::HashSet<u32> {
    process_pairs().into_iter().map(|(p, _)| p).collect()
}

/// `root` e i suoi discendenti vivi, in ampiezza (il primo è sempre `root`, se esiste).
fn tree_pids(root: u32, pairs: &[(u32, u32)]) -> Vec<u32> {
    if !pairs.iter().any(|(p, _)| *p == root) {
        return Vec::new();
    }
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() && out.len() < 512 {
        let parent = out[i];
        for (p, pp) in pairs {
            if *pp == parent && *p != parent && !out.contains(p) {
                out.push(*p);
            }
        }
        i += 1;
    }
    out
}

/// `root` e i suoi processi discendenti ancora vivi, dal più vicino (in ampiezza). Vuoto se
/// l'elenco dei processi non è leggibile.
pub fn process_tree(root: u32) -> Vec<u32> {
    tree_pids(root, &process_pairs())
}

/// Come [`process_tree`] per ognuna delle radici, con una sola istantanea dei processi.
pub fn process_trees(roots: &[u32]) -> Vec<Vec<u32>> {
    let pairs = process_pairs();
    roots.iter().map(|root| tree_pids(*root, &pairs)).collect()
}

/// Riga di comando di un processo (`NtQueryInformationProcess(ProcessCommandLineInformation)`),
/// vuota se il processo non è leggibile.
fn process_cmdline(pid: u32) -> String {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            processhandle: *mut core::ffi::c_void,
            processinformationclass: u32,
            processinformation: *mut core::ffi::c_void,
            processinformationlength: u32,
            returnlength: *mut u32,
        ) -> i32;
    }
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
    // SAFETY: handle chiuso prima di uscire; buffer allineato e della dimensione dichiarata.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return String::new() };
    let mut raw = vec![0usize; 2048];
    let bytes_len = raw.len() * std::mem::size_of::<usize>();
    let mut ret = 0u32;
    let status = unsafe {
        NtQueryInformationProcess(
            h.0,
            PROCESS_COMMAND_LINE_INFORMATION,
            raw.as_mut_ptr() as *mut core::ffi::c_void,
            bytes_len as u32,
            &mut ret,
        )
    };
    let _ = unsafe { CloseHandle(h) };
    if status < 0 || ret < 4 {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(raw.as_ptr() as *const u8, bytes_len) };
    let len = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
    if len == 0 {
        return String::new();
    }
    let ptr_off = if cfg!(target_pointer_width = "64") { 8 } else { 4 };
    let ptr_size = std::mem::size_of::<usize>();
    if (ret as usize) < ptr_off + ptr_size {
        return String::new();
    }
    let mut ptr_bytes = [0u8; 8];
    ptr_bytes[..ptr_size].copy_from_slice(&bytes[ptr_off..ptr_off + ptr_size]);
    let raw_ptr = usize::from_le_bytes(ptr_bytes);
    let base = bytes.as_ptr() as usize;
    let (start, len) = if raw_ptr >= base && raw_ptr.checked_add(len).is_some_and(|end| end <= base + bytes.len()) {
        (raw_ptr - base, len)
    } else {
        // Il puntatore non è stato ribasato nel buffer: la stringa segue l'UNICODE_STRING.
        let data_off = ptr_off + ptr_size;
        if data_off + len > bytes.len() {
            return String::new();
        }
        (data_off, len)
    };
    let slice = &bytes[start..start + len];
    let wide: Vec<u16> = slice.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&wide)
}

/// Riga di comando di un processo, `None` se non è leggibile o è vuota.
pub fn process_command_line(pid: u32) -> Option<String> {
    let cmd = process_cmdline(pid);
    (!cmd.is_empty()).then_some(cmd)
}

/// Per ogni radice, lei e i suoi processi discendenti ancora vivi, con nome dell'eseguibile e riga di
/// comando. L'elenco dei processi si legge una volta sola; se non è leggibile le liste sono vuote.
pub fn process_trees_info(roots: &[u32]) -> Vec<Vec<ProcessInfo>> {
    let all = process_entries();
    let pairs: Vec<(u32, u32)> = all.iter().map(|p| (p.pid, p.parent)).collect();
    let info = |pid: u32| {
        let mut p = all.iter().find(|e| e.pid == pid)?.clone();
        p.cmdline = process_cmdline(pid);
        Some(p)
    };
    roots.iter().map(|root| tree_pids(*root, &pairs).into_iter().filter_map(info).collect()).collect()
}

/// True se `path` esiste ed è bloccato da un altro processo: l'apertura in scrittura senza
/// condivisione fallisce (eseguibile in esecuzione) oppure un `LockFileEx` esclusivo non
/// bloccante non riesce (lock di byte del file). False se il file manca o è libero.
pub fn is_file_locked(path: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx, UnlockFileEx};
    use windows::Win32::System::IO::OVERLAPPED;
    let file = match std::fs::OpenOptions::new().read(true).write(true).share_mode(0).open(path) {
        Ok(f) => f,
        // 32 = ERROR_SHARING_VIOLATION, 33 = ERROR_LOCK_VIOLATION.
        Err(e) => return matches!(e.raw_os_error(), Some(32 | 33)),
    };
    let h = HANDLE(file.as_raw_handle() as _);
    let mut ov = OVERLAPPED::default();
    // SAFETY: `h` è l'handle valido del file appena aperto, `ov` vive per la durata delle chiamate.
    unsafe {
        if LockFileEx(h, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, Some(0), u32::MAX, u32::MAX, &mut ov).is_ok() {
            let _ = UnlockFileEx(h, Some(0), u32::MAX, u32::MAX, &mut ov);
            false
        } else {
            true
        }
    }
}

/// Apre (creandolo se manca) un file in lettura e scrittura che, finché resta aperto, gli altri
/// possono solo leggere. Se un altro lo tiene già aperto in scrittura l'errore è `WouldBlock`.
pub fn open_exclusive(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(FILE_SHARE_READ).open(path);
    file.map_err(|e| match e.raw_os_error() {
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION.
        Some(32 | 33) => std::io::Error::new(std::io::ErrorKind::WouldBlock, e),
        _ => e,
    })
}

/// Mostra un errore che impedisce l'avvio (nessuna finestra dell'app esiste ancora).
pub fn fatal_message(msg: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(msg), w!("Spritzer"), MB_OK | MB_ICONERROR);
    }
}

/// Mostra un'informazione (es. l'aiuto della riga di comando) senza aprire la finestra dell'app.
pub fn info_message(msg: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(msg), w!("Spritzer"), MB_OK | MB_ICONINFORMATION);
    }
}

/// Scrive `text` sulla console/redirezione del processo (stdout, o stderr se `error`). Con
/// output rediretto (pipe/file) scrive UTF-8; altrimenti si aggancia alla console del processo
/// padre (l'exe è senza console). False se non c'è nessuna console (avvio da collegamento o
/// Esplora risorse): il chiamante ripiega su un MessageBox.
pub fn print_console(text: &str, error: bool) -> bool {
    use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, WriteFile};
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, CONSOLE_MODE, GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, WriteConsoleW,
    };
    let write_console = |h: HANDLE, s: &str| -> bool {
        let wide: Vec<u16> = s.encode_utf16().collect();
        let mut done = 0u32;
        // SAFETY: `h` è un handle di console valido, il buffer vive per tutta la chiamata.
        unsafe { WriteConsoleW(h, &wide, Some(&mut done), None).is_ok() }
    };
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let valid = |h: &HANDLE| !h.is_invalid() && h.0 as isize != 0;
    // SAFETY: chiamate Win32 su handle ottenuti qui.
    unsafe {
        let std = GetStdHandle(if error { STD_ERROR_HANDLE } else { STD_OUTPUT_HANDLE }).ok().filter(valid);
        if let Some(h) = std {
            let mut mode = CONSOLE_MODE::default();
            if GetConsoleMode(h, &mut mode).is_ok() {
                return write_console(h, &format!("{text}\r\n"));
            }
            let mut done = 0u32;
            return WriteFile(h, Some(format!("{text}\r\n").as_bytes()), Some(&mut done), None).is_ok();
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return false;
        }
        let Ok(h) = CreateFileW(w!("CONOUT$"), (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None) else {
            return false;
        };
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        // La shell ha già stampato il prompt (non aspetta le app grafiche): riga vuota davanti.
        let ok = write_console(h, &format!("\r\n{text}\r\n"));
        let _ = windows::Win32::Foundation::CloseHandle(h);
        ok
    }
}

// ---------- canale degli hook: `spritzer.exe hook` → finestra principale ----------

/// `dwData` dei messaggi `WM_COPYDATA` del bridge ("SPH" + versione 1).
const COPYDATA_TAG: usize = 0x5350_4801;
const SEND_TIMEOUT_MS: u32 = 1000;

/// Consegna `data` alla finestra principale `window` (id da `Window::id`, passato ai processi
/// figli nell'ambiente). False se la finestra non esiste più o non è di spritzer.
pub fn send_to_window(window: isize, data: &[u8]) -> bool {
    send_tagged(window, COPYDATA_TAG, data, SEND_TIMEOUT_MS)
}

fn send_tagged(window: isize, tag: usize, data: &[u8], timeout_ms: u32) -> bool {
    let hwnd = HWND(window as _);
    // SAFETY: chiamate su un handle di finestra qualsiasi: se non è valido falliscono.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        if String::from_utf16_lossy(&class[..n.min(class.len())]) != super::window::CLASS_NAME_STR {
            return false;
        }
        let cds = COPYDATASTRUCT { dwData: tag, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
        let r = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const _ as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            timeout_ms,
            None,
        );
        r.0 != 0
    }
}

/// Finestra principale di un'altra istanza di spritzer già aperta, cercata per classe (come
/// fa il bridge degli hook), se c'è.
pub fn find_app_window() -> Option<isize> {
    // SAFETY: ricerca per classe tra le finestre di primo livello.
    let hwnd = unsafe { FindWindowW(super::window::CLASS_NAME, None) }.ok()?;
    Some(hwnd.0 as isize)
}

/// `dwData` del messaggio di avvio da riga di comando ("SPL" + versione 1): JSON di `Launch`.
const LAUNCH_TAG: usize = 0x5350_4C01;
const LAUNCH_TIMEOUT_MS: u32 = 5000;
const LAUNCH_MAX: u32 = 64 * 1024;

/// Invia a `window` il comando di avvio (JSON di `entity::cli_launch::Launch`) e consente alla
/// finestra di portarsi in primo piano. False se non è stato consegnato.
pub fn send_launch(window: isize, json: &[u8]) -> bool {
    if json.len() as u32 > LAUNCH_MAX {
        return false;
    }
    // SAFETY: il pid della finestra è letto da un handle qualsiasi; se non è valido resta 0.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(HWND(window as _), Some(&mut pid as *mut u32));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
    }
    send_tagged(window, LAUNCH_TAG, json, LAUNCH_TIMEOUT_MS)
}

/// Comando di avvio di un `WM_COPYDATA` (lato app), se il messaggio è di quel tipo.
///
/// # Safety
/// Come [`read_copydata`].
pub(super) unsafe fn read_launch<'a>(lp: LPARAM) -> Option<&'a [u8]> {
    let cds = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
    if cds.dwData != LAUNCH_TAG || cds.lpData.is_null() || cds.cbData > LAUNCH_MAX {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) })
}

/// Dati di un `WM_COPYDATA` del bridge (lato app).
///
/// # Safety
/// `lp` deve essere l'`LPARAM` di un `WM_COPYDATA` appena ricevuto (puntatore valido per la
/// durata della gestione del messaggio).
pub(super) unsafe fn read_copydata<'a>(lp: LPARAM) -> Option<&'a [u8]> {
    let cds = unsafe { (lp.0 as *const COPYDATASTRUCT).as_ref() }?;
    if cds.dwData != COPYDATA_TAG || cds.lpData.is_null() || cds.cbData > 256 {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) })
}

/// Priorità di CPU bassa (`true`, `THREAD_PRIORITY_BELOW_NORMAL`) o normale (`false`) del thread
/// corrente: per i thread dell'indice di ricerca, così terminali ed editor restano reattivi.
/// L'I/O resta a priorità normale: con `THREAD_MODE_BACKGROUND_BEGIN` (I/O «molto bassa») la
/// lettura a freddo con l'antivirus attivo era 2,6 volte più lenta a sistema fermo e quasi
/// ferma con altro I/O in corso (una build); la UI non fa I/O dell'indice, quindi non ne
/// risente. Per limitare l'I/O si usa [`set_file_io_priority`] sui singoli file aperti.
/// `false` se il sistema rifiuta.
pub fn set_low_priority(on: bool) -> bool {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL};
    let prio = if on { THREAD_PRIORITY_BELOW_NORMAL } else { THREAD_PRIORITY_NORMAL };
    // SAFETY: pseudo-handle del thread corrente, sempre valido.
    unsafe { SetThreadPriority(GetCurrentThread(), prio).is_ok() }
}

/// Priorità di I/O di un file aperto (a livello di handle, non di thread).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoPriority {
    Normal,
    Low,
    VeryLow,
}

/// Imposta la priorità di I/O delle letture sul file aperto `file` (Windows:
/// `SetFileInformationByHandle` con `FileIoPriorityHintInfo`; è un suggerimento e il driver può
/// ignorarlo). Vale per l'handle, non per il thread: gli altri file restano alla priorità
/// normale. Va chiamata subito dopo l'apertura; `false` se il sistema rifiuta.
pub fn set_file_io_priority(file: &std::fs::File, priority: IoPriority) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_IO_PRIORITY_HINT_INFO, FileIoPriorityHintInfo, IoPriorityHintLow, IoPriorityHintNormal, IoPriorityHintVeryLow, SetFileInformationByHandle,
    };
    let hint = match priority {
        IoPriority::Normal => IoPriorityHintNormal,
        IoPriority::Low => IoPriorityHintLow,
        IoPriority::VeryLow => IoPriorityHintVeryLow,
    };
    // La struttura va allineata a 8 byte (documentazione Win32), mentre `FILE_IO_PRIORITY_HINT_INFO`
    // del crate ha l'allineamento naturale di 4: la si avvolge in un tipo allineato a 8.
    #[repr(C, align(8))]
    struct Aligned(FILE_IO_PRIORITY_HINT_INFO);
    let info = Aligned(FILE_IO_PRIORITY_HINT_INFO { PriorityHint: hint });
    let handle = HANDLE(file.as_raw_handle() as _);
    // SAFETY: `handle` è l'handle aperto del file; `info` vive per la durata della chiamata ed è
    // allineato a 8 byte; la dimensione è quella della struttura attesa dal sistema.
    unsafe {
        SetFileInformationByHandle(
            handle,
            FileIoPriorityHintInfo,
            &info.0 as *const FILE_IO_PRIORITY_HINT_INFO as *const std::ffi::c_void,
            std::mem::size_of::<FILE_IO_PRIORITY_HINT_INFO>() as u32,
        )
        .is_ok()
    }
}

/// Memoria privata (commit) del processo corrente, in byte; 0 se il sistema non risponde. Solo
/// per le misure dei test (`PROCESS_MEMORY_COUNTERS_EX::PrivateUsage`).
#[cfg(test)]
pub fn private_bytes() -> usize {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set: usize,
        working_set: usize,
        quota_peak_paged_pool: usize,
        quota_paged_pool: usize,
        quota_peak_non_paged_pool: usize,
        quota_non_paged_pool: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Counters::default() };
    // SAFETY: pseudo-handle del processo corrente; `c` è della dimensione dichiarata in `cb`.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok != 0 { c.private_usage } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_file_locked_detects_shared_and_missing() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("spritzer-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("app.exe");
        std::fs::write(&f, b"x").unwrap();
        assert!(!is_file_locked(&f), "file libero");
        assert!(!is_file_locked(&d.join("manca.exe")), "file inesistente");
        let held = std::fs::OpenOptions::new().write(true).share_mode(0).open(&f).unwrap();
        assert!(is_file_locked(&f), "aperto senza condivisione");
        drop(held);
        assert!(!is_file_locked(&f), "di nuovo libero");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn file_io_priority_accetta_le_tre_priorita() {
        let d = std::env::temp_dir().join(format!("spritzer-ioprio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("x.txt");
        std::fs::write(&path, b"ciao").unwrap();
        let file = std::fs::File::open(&path).unwrap();
        for p in [IoPriority::Normal, IoPriority::Low, IoPriority::VeryLow] {
            assert!(set_file_io_priority(&file, p), "priorità {p:?} rifiutata");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn process_trees_info_has_root_names() {
        let me = std::process::id();
        let lists = process_trees_info(&[u32::MAX - 2, me]);
        let list = &lists[1];
        assert_eq!(list.first().map(|p| p.pid), Some(me));
        assert!(!list[0].name.is_empty());
        assert!(lists[0].is_empty(), "processo inesistente");
    }

    #[test]
    fn process_tree_contains_children() {
        let me = std::process::id();
        let mut child = Command::new("cmd.exe");
        no_console(child.args(["/c", "ping", "-n", "3", "127.0.0.1"]));
        let mut child = child.stdout(std::process::Stdio::null()).spawn().unwrap();
        let tree = process_tree(me);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(tree.first(), Some(&me));
        assert!(tree.contains(&child.id()), "il figlio è nell'albero");
        assert!(process_tree(u32::MAX - 2).is_empty(), "processo inesistente");
        let trees = process_trees(&[u32::MAX - 2, me]);
        assert!(trees[0].is_empty() && trees[1].first() == Some(&me), "un albero per radice, nell'ordine");
    }
}
