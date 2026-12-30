//! Processo in una pseudo console di Windows (ConPTY).
//!
//! Schema: due pipe anonime (input e output), `CreatePseudoConsole` sui loro estremi lato
//! console, `CreateProcessW` con `STARTUPINFOEXW` e l'attributo `PSEUDOCONSOLE`. L'output si
//! legge in un thread dedicato; un secondo thread aspetta la fine del processo; un terzo scrive
//! l'input, preso da una coda: chi scrive (il thread UI) non aspetta mai la console. Tutti i
//! processi finiscono in un Job Object con `KILL_ON_JOB_CLOSE`: muoiono con spritzer anche se
//! spritzer va in crash.

use crate::control::pty::{Event, Inbox};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

/// Variabili d'ambiente impostate per ogni programma avviato.
const TERM_ENV: [(&str, &str); 4] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("TERM_PROGRAM", "spritzer"),
    ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
];
/// Variabili ereditate da togliere: indicherebbero ai programmi un terminale diverso.
const DROP_ENV: [&str; 2] = ["WT_SESSION", "WT_PROFILE_ID"];

/// Buffer della pipe di input.
const INPUT_PIPE_SIZE: u32 = 128 * 1024;
/// Input in coda oltre il quale un thread di lavoro che scrive (caricamento di file) aspetta che
/// la console smaltisca: la coda non cresce quanto il file.
const INPUT_HIGH_WATER: usize = 256 * 1024;
/// Input in coda oltre il quale anche il thread UI viene rifiutato: una console che non legge più
/// non deve far crescere la memoria senza fine.
const INPUT_MAX_QUEUED: usize = 64 << 20;
const READ_BUF: usize = 16 * 1024;
/// Stack dei thread per pane: fanno solo I/O bloccante.
const THREAD_STACK: usize = 64 * 1024;

fn owned(h: HANDLE) -> OwnedHandle {
    // SAFETY: `h` è un handle valido appena restituito dal sistema e non ancora posseduto da
    // nessun altro: da qui in poi lo chiude `OwnedHandle`.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

fn raw(h: &impl AsRawHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn coord(cols: u16, rows: u16) -> COORD {
    COORD { X: cols.max(1).min(i16::MAX as u16) as i16, Y: rows.max(1).min(i16::MAX as u16) as i16 }
}

/// Job Object che termina tutti i processi assegnati quando l'ultimo handle si chiude.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: creazione di un job anonimo; l'handle è subito posseduto da `Job`.
        let job = owned(unsafe { CreateJobObjectW(None, PCWSTR::null()) }?);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` vive per tutta la chiamata e la dimensione passata è la sua.
        unsafe {
            SetInformationJobObject(
                raw(&job),
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }?;
        Ok(Self(job))
    }

    /// Mette un processo (e quelli che creerà) nel job.
    pub(super) fn assign(&self, process: &impl AsRawHandle) -> io::Result<()> {
        // SAFETY: entrambi gli handle sono validi per tutta la chiamata.
        Ok(unsafe { AssignProcessToJobObject(raw(&self.0), raw(process)) }?)
    }

    /// Termina subito tutti i processi del job.
    pub(super) fn terminate(&self) {
        // SAFETY: l'handle del job è valido finché esiste `self`.
        let _ = unsafe { TerminateJobObject(raw(&self.0), 1) };
    }
}

/// Cosa avviare.
pub struct Spawn<'a> {
    /// Riga di comando completa (eseguibile cercato nel PATH).
    pub command_line: &'a str,
    pub cwd: &'a str,
    pub cols: u16,
    pub rows: u16,
    /// Variabili d'ambiente in più per questo processo (es. `SPRITZER_PANE`, vedi src/boundary/cli/hook.rs).
    pub env: &'a [(&'a str, String)],
}

/// Stato della coda dell'input.
#[derive(Default)]
struct InputState {
    chunks: VecDeque<Vec<u8>>,
    /// Byte in coda, compreso il blocco che il thread sta scrivendo.
    bytes: usize,
    /// Pane chiuso o pipe rotta: non si accetta altro.
    closed: bool,
}

/// Coda dell'input verso la pseudo console. `WriteFile` sulla pipe si ferma finché la console
/// non legge (console occupata, programma fermo, testo incollato più grande del buffer): fatta
/// dal thread UI bloccherebbe la finestra, quindi la fa un thread per pane che prende da qui.
#[derive(Default)]
struct InputQueue {
    state: Mutex<InputState>,
    /// C'è input da scrivere, o la coda è stata chiusa.
    ready: Condvar,
    /// La coda è scesa: chi aspettava spazio può riprovare.
    space: Condvar,
}

impl InputQueue {
    fn lock(&self) -> MutexGuard<'_, InputState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Accoda `bytes` nell'ordine di arrivo. Con `wait` (thread di lavoro) aspetta che la coda
    /// scenda sotto [`INPUT_HIGH_WATER`]; senza (thread UI) non aspetta mai.
    fn push(&self, bytes: &[u8], wait: bool) -> io::Result<()> {
        // Chi smaltisce l'output scrive le risposte del terminale a ogni pezzo, quasi sempre
        // vuote: niente lucchetto né risveglio del thread per quelle.
        if bytes.is_empty() {
            return Ok(());
        }
        let mut q = self.lock();
        while wait && !q.closed && q.bytes > INPUT_HIGH_WATER {
            q = self.space.wait(q).unwrap_or_else(|e| e.into_inner());
        }
        if q.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if q.bytes + bytes.len() > INPUT_MAX_QUEUED {
            return Err(io::Error::new(io::ErrorKind::WouldBlock, "il programma non legge l'input"));
        }
        q.bytes += bytes.len();
        q.chunks.push_back(bytes.to_vec());
        drop(q);
        self.ready.notify_one();
        Ok(())
    }

    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
        self.space.notify_all();
    }

    /// Corpo del thread di scrittura: un blocco alla volta, finché la coda non viene chiusa o
    /// la pipe si rompe (la console è stata chiusa).
    fn run(&self, mut pipe: File) {
        loop {
            let mut q = self.lock();
            while q.chunks.is_empty() && !q.closed {
                q = self.ready.wait(q).unwrap_or_else(|e| e.into_inner());
            }
            let Some(chunk) = q.chunks.pop_front() else { return };
            drop(q);
            let ok = pipe.write_all(&chunk).is_ok();
            let mut q = self.lock();
            q.bytes = q.bytes.saturating_sub(chunk.len());
            if !ok {
                q.closed = true;
                q.chunks.clear();
                q.bytes = 0;
            }
            drop(q);
            self.space.notify_all();
            if !ok {
                return;
            }
        }
    }
}

/// Scrittore dell'input per un thread di lavoro che invia molti dati (caricamento di file): passa
/// dalla stessa coda del thread UI, quindi l'ordine fra i due resta quello delle chiamate, e
/// aspetta quando la console non smaltisce.
pub struct Writer(Arc<InputQueue>);

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.push(buf, true)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Un processo nella sua pseudo console. Il drop termina il processo e chiude la console.
pub struct Pty {
    hpc: HPCON,
    process: OwnedHandle,
    input: Arc<InputQueue>,
    pub pid: u32,
    /// Pane in chiusura: i thread scartano l'output invece di accodarlo.
    stop: Arc<AtomicBool>,
}

impl Pty {
    /// Avvia il processo. L'output e l'uscita arrivano in `inbox` con chiave `key`.
    pub fn spawn(spec: &Spawn, job: Option<&Job>, inbox: Arc<Inbox>, key: u32) -> io::Result<Self> {
        let (in_read, in_write) = pipe(INPUT_PIPE_SIZE)?;
        let (out_read, out_write) = pipe(0)?;
        // SAFETY: gli handle delle pipe sono validi; la console ne duplica gli estremi.
        let hpc = unsafe { CreatePseudoConsole(coord(spec.cols, spec.rows), raw(&in_read), raw(&out_write), 0) }?;
        // Gli estremi lato console ora appartengono a conhost: chiuderli qui è ciò che fa
        // arrivare EOF al lettore quando la console si chiude.
        drop(in_read);
        drop(out_write);

        let pi = match start_process(spec, hpc, job) {
            Ok(pi) => pi,
            Err(e) => {
                // SAFETY: `hpc` è valida e non più usata dopo questa chiamata.
                unsafe { ClosePseudoConsole(hpc) };
                return Err(e);
            }
        };
        let process = owned(pi.hProcess);
        drop(owned(pi.hThread));

        let stop = Arc::new(AtomicBool::new(false));
        let input = Arc::new(InputQueue::default());
        let pty = Self { hpc, process, input: input.clone(), pid: pi.dwProcessId, stop: stop.clone() };

        // L'estremo di scrittura appartiene al thread: si chiude quando il thread finisce.
        let pipe = File::from(in_write);
        std::thread::Builder::new().name(format!("pty-write-{key}")).stack_size(THREAD_STACK).spawn(move || input.run(pipe))?;

        let mut output = File::from(out_read);
        let (q, s) = (inbox.clone(), stop.clone());
        std::thread::Builder::new().name(format!("pty-read-{key}")).stack_size(THREAD_STACK).spawn(move || {
            let mut buf = vec![0u8; READ_BUF];
            // EOF (o errore) arriva quando la pseudo console viene chiusa.
            while let Ok(n @ 1..) = output.read(&mut buf) {
                // Anche in chiusura si continua a leggere: ClosePseudoConsole può attendere
                // che l'output sia stato svuotato.
                if !s.load(Ordering::Relaxed) {
                    q.push(key, Event::Output(buf[..n].to_vec()), &s);
                }
            }
        })?;

        let waited = pty.process.try_clone()?;
        std::thread::Builder::new().name(format!("pty-wait-{key}")).stack_size(THREAD_STACK).spawn(move || {
            let mut code = 0u32;
            // SAFETY: `waited` è un handle duplicato posseduto da questo thread.
            unsafe {
                WaitForSingleObject(raw(&waited), INFINITE);
                let _ = GetExitCodeProcess(raw(&waited), &mut code);
            }
            inbox.push(key, Event::Exited(code), &stop);
        })?;
        Ok(pty)
    }

    /// Accoda input (tasti, incolla, risposte del terminale) per il programma e ritorna subito:
    /// lo scrive il thread del pane, nell'ordine delle chiamate. Errore se la console è chiusa
    /// o se non legge più da così tanto che la coda è piena.
    pub fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.input.push(bytes, false)
    }

    /// Scrittore per un thread che invia molti dati (caricamento di file): stessa coda di
    /// [`Pty::write`], con attesa quando la console non smaltisce.
    pub fn input_writer(&self) -> io::Result<Writer> {
        Ok(Writer(self.input.clone()))
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        // SAFETY: `hpc` resta valida finché esiste `self`.
        let _ = unsafe { ResizePseudoConsole(self.hpc, coord(cols, rows)) };
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.input.close();
        // SAFETY: l'handle del processo è valido finché esiste `self`.
        unsafe {
            if WaitForSingleObject(raw(&self.process), 0) == WAIT_TIMEOUT {
                let _ = TerminateProcess(raw(&self.process), 1);
            }
        }
        // `ClosePseudoConsole` può aspettare che conhost finisca (sulle versioni di Windows prima
        // della 24H2 aspetta sempre): si chiude su un thread, così chiudere un pane o tutta la
        // finestra non ferma la UI. Il lettore continua a svuotare l'output fino a EOF.
        let hpc = self.hpc.0 as usize;
        // SAFETY: `hpc` è valida e da qui in poi la usa solo questa chiamata, una volta sola.
        let close = move || unsafe { ClosePseudoConsole(HPCON(hpc as _)) };
        if std::thread::Builder::new().name("pty-close".into()).stack_size(THREAD_STACK).spawn(close).is_err() {
            close();
        }
    }
}

fn pipe(size: u32) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w) = (HANDLE::default(), HANDLE::default());
    // SAFETY: i puntatori di uscita sono validi; gli handle (non ereditabili) vengono
    // subito presi in carico da `OwnedHandle`.
    unsafe { CreatePipe(&mut r, &mut w, None, size) }?;
    Ok((owned(r), owned(w)))
}

/// `CreateProcessW` con la pseudo console come console del processo.
fn start_process(spec: &Spawn, hpc: HPCON, job: Option<&Job>) -> io::Result<PROCESS_INFORMATION> {
    // Lista attributi: prima chiamata per la dimensione (fallisce di proposito), poi la vera.
    let mut size = 0usize;
    // SAFETY: con lista nulla la funzione scrive solo la dimensione richiesta in `size`.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
    // `usize` per avere l'allineamento a puntatore richiesto dalla lista.
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
    // SAFETY: `storage` ha almeno `size` byte e vive fino a DeleteProcThreadAttributeList.
    unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut size) }?;
    let result = (|| {
        // SAFETY: per PSEUDOCONSOLE il valore è l'HPCON stesso (non un puntatore a esso).
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(hpc.0 as *const _),
                size_of::<HPCON>(),
                None,
                None,
            )
        }?;
        let mut si = STARTUPINFOEXW::default();
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // Handle standard nulli con STARTF_USESTDHANDLES: il processo non eredita quelli di
        // spritzer e usa solo la pseudo console.
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.lpAttributeList = list;

        let mut cmd: Vec<u16> = spec.command_line.encode_utf16().chain(Some(0)).collect();
        let cwd: Vec<u16> = spec.cwd.encode_utf16().chain(Some(0)).collect();
        let env = env_block(std::env::vars_os(), spec.env);
        let mut flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT;
        if job.is_some() {
            // Sospeso finché non è nel job, così anche i figli nascono dentro il job.
            flags |= CREATE_SUSPENDED;
        }
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: tutti i buffer (riga di comando modificabile, cartella, ambiente, startup
        // info) vivono per tutta la chiamata; nessun handle viene ereditato.
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(cmd.as_mut_ptr())),
                None,
                None,
                false,
                flags,
                Some(env.as_ptr().cast()),
                PCWSTR(cwd.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        }?;
        if let Some(job) = job {
            // SAFETY: handle di processo e thread appena creati e validi.
            unsafe {
                // Fallisce solo in casi rari (job annidati non permessi): il processo parte lo stesso.
                let _ = AssignProcessToJobObject(raw(&job.0), pi.hProcess);
                ResumeThread(pi.hThread);
            }
        }
        Ok(pi)
    })();
    // SAFETY: la lista è stata inizializzata sopra e non viene più usata.
    unsafe { DeleteProcThreadAttributeList(list) };
    result.map_err(|e: windows::core::Error| io::Error::from_raw_os_error(e.code().0 & 0xffff))
}

/// Blocco ambiente UTF-16 (`K=V\0...\0\0`): ambiente di spritzer più [`TERM_ENV`] ed
/// `extra`, meno [`DROP_ENV`], ordinato senza distinzione di maiuscole come vuole Windows.
fn env_block(vars: impl Iterator<Item = (OsString, OsString)>, extra: &[(&str, String)]) -> Vec<u16> {
    let replaced = |k: &OsString| {
        let k = k.to_string_lossy();
        TERM_ENV.iter().any(|(n, _)| k.eq_ignore_ascii_case(n))
            || DROP_ENV.iter().any(|n| k.eq_ignore_ascii_case(n))
            || extra.iter().any(|(n, _)| k.eq_ignore_ascii_case(n))
    };
    let mut all: Vec<(OsString, OsString)> = vars.filter(|(k, _)| !replaced(k)).collect();
    all.extend(TERM_ENV.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    all.extend(extra.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
    all.sort_by_cached_key(|(k, _)| k.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (k, v) in all {
        block.extend(k.encode_wide());
        block.push(u16::from(b'='));
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_block_overrides_and_sorts() {
        let vars = [("Path", "C:\\bin"), ("TERM", "dumb"), ("WT_SESSION", "x"), ("alpha", "1"), ("SPRITZER_PANE", "9")]
            .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let block = env_block(vars.into_iter(), &[("SPRITZER_PANE", "3".into())]);
        assert_eq!(block[block.len() - 2..], [0, 0]);
        let text = String::from_utf16(&block).unwrap();
        let entries: Vec<&str> = text.split('\0').filter(|s| !s.is_empty()).collect();
        assert_eq!(
            entries,
            [
                "alpha=1",
                "COLORTERM=truecolor",
                "Path=C:\\bin",
                "SPRITZER_PANE=3",
                "TERM=xterm-256color",
                "TERM_PROGRAM=spritzer",
                concat!("TERM_PROGRAM_VERSION=", env!("CARGO_PKG_VERSION")),
            ]
        );
    }

    /// Avvio reale: `cmd /c echo` in una ConPTY, output ed uscita arrivano nella coda.
    #[test]
    fn runs_a_process_and_reports_exit() {
        let inbox = Arc::new(Inbox::new(crate::control::input::Waker::default()));
        let cwd = std::env::temp_dir();
        let spec = Spawn { command_line: "cmd.exe /d /c echo spritzer-ok", cwd: &cwd.to_string_lossy(), cols: 80, rows: 24, env: &[] };
        let job = Job::new().ok();
        let pty = Pty::spawn(&spec, job.as_ref(), inbox.clone(), 7).unwrap();
        assert!(pty.pid > 0);
        let mut out = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut exited = None;
        // L'output può arrivare dopo l'uscita: aspetta entrambi.
        while std::time::Instant::now() < deadline
            && (exited.is_none() || !String::from_utf8_lossy(&out).contains("spritzer-ok"))
        {
            for (key, ev) in inbox.drain() {
                assert_eq!(key, 7);
                match ev {
                    Event::Output(b) => out.extend(b),
                    Event::Exited(c) => exited = Some(c),
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        drop(pty);
        assert_eq!(exited, Some(0));
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains("spritzer-ok"), "{text:?}");
    }

    /// Scrivere molto più del buffer della pipe a un programma che non legge non ferma chi
    /// scrive: l'input resta in coda e il pane si chiude lo stesso.
    #[test]
    fn write_never_blocks_the_caller() {
        let inbox = Arc::new(Inbox::new(crate::control::input::Waker::default()));
        let cwd = std::env::temp_dir();
        let spec = Spawn { command_line: "cmd.exe /d /c ping -n 30 127.0.0.1", cwd: &cwd.to_string_lossy(), cols: 80, rows: 24, env: &[] };
        let job = Job::new().ok();
        let pty = Pty::spawn(&spec, job.as_ref(), inbox.clone(), 9).unwrap();
        let block = vec![b'x'; 1 << 20];
        let start = std::time::Instant::now();
        for _ in 0..8 {
            pty.write(&block).unwrap();
        }
        drop(pty);
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
    }

    /// La coda tiene l'ordine, rifiuta dopo la chiusura e oltre il tetto.
    #[test]
    fn input_queue_order_and_limits() {
        let q = InputQueue::default();
        q.push(b"ab", false).unwrap();
        q.push(b"cd", false).unwrap();
        {
            let s = q.lock();
            assert_eq!(s.bytes, 4);
            assert_eq!(s.chunks.iter().flatten().copied().collect::<Vec<u8>>(), b"abcd");
        }
        let big = vec![0u8; INPUT_MAX_QUEUED];
        assert_eq!(q.push(&big, false).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        q.close();
        assert_eq!(q.push(b"x", false).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        // Chi aspettava spazio si sblocca alla chiusura invece di restare fermo.
        assert_eq!(q.push(b"x", true).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }

    /// Variabile che accende [`key_reader`] nel processo figlio.
    const READER_ENV: &str = "SPRITZER_TEST_KEY_READER";

    /// Non è una prova: è il programma avviato da [`esc_and_ctrl_letters_reach_the_program`]. Mette
    /// la console in modalità grezza, come gli agenti (in quella a righe conhost usa Ctrl+S per
    /// fermare l'output), e scrive `<tasto:carattere:modificatori>` per ogni pressione.
    #[test]
    #[ignore = "processo figlio di esc_and_ctrl_letters_reach_the_program"]
    fn key_reader() {
        use windows::Win32::System::Console::{ENABLE_WINDOW_INPUT, GetStdHandle, INPUT_RECORD, KEY_EVENT, ReadConsoleInputW, STD_INPUT_HANDLE, SetConsoleMode};
        if std::env::var_os(READER_ENV).is_none() {
            return;
        }
        // SAFETY: handle della console di questo processo; `rec` e `n` vivono per tutta la chiamata
        // e il record si legge come tasto solo se è di quel tipo.
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE).unwrap();
            SetConsoleMode(input, ENABLE_WINDOW_INPUT).unwrap();
            println!("<pronto>");
            let (mut rec, mut n) = ([INPUT_RECORD::default(); 1], 0u32);
            while ReadConsoleInputW(input, &mut rec, &mut n).is_ok() {
                let key = rec[0].Event.KeyEvent;
                if u32::from(rec[0].EventType) == KEY_EVENT && key.bKeyDown.as_bool() {
                    println!("<{:x}:{:x}:{:x}>", key.wVirtualKeyCode, key.uChar.UnicodeChar, key.dwControlKeyState);
                }
            }
        }
    }

    /// I tasti che l'app manda come caratteri arrivano al programma attraverso conhost come tasti
    /// veri: in particolare Esc si riconosce anche dopo Ctrl+S e Ctrl+X, e non si attacca al tasto
    /// che segue (Alt+tasto).
    #[test]
    fn esc_and_ctrl_letters_reach_the_program() {
        use crate::entity::keys::char_input;
        let inbox = Arc::new(Inbox::new(crate::control::input::Waker::default()));
        let cwd = std::env::temp_dir();
        let exe = std::env::current_exe().unwrap();
        let reader = module_path!().split_once("::").unwrap().1;
        let command_line = format!("\"{}\" {reader}::key_reader --exact --ignored --nocapture", exe.display());
        let env = [(READER_ENV, "1".to_string())];
        let spec = Spawn { command_line: &command_line, cwd: &cwd.to_string_lossy(), cols: 80, rows: 24, env: &env };
        let job = Job::new().ok();
        let pty = Pty::spawn(&spec, job.as_ref(), inbox.clone(), 7).unwrap();
        let mut out = Vec::new();
        // Aspetta che `what` compaia `times` volte nell'output.
        let mut wait_for = |what: &str, times: usize| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                for (_, ev) in inbox.drain() {
                    if let Event::Output(b) = ev {
                        out.extend(b);
                    }
                }
                let text = String::from_utf8_lossy(&out);
                if text.matches(what).count() >= times {
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "manca {what} ({times}): {text:?}");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        wait_for("<pronto>", 1);
        // Carattere mandato, pressione attesa (8 = Ctrl sinistro), quante volte finora.
        let keys = [
            ('\u{1b}', "<1b:1b:0>", 1),
            ('\u{13}', "<53:13:8>", 1),
            ('\u{1b}', "<1b:1b:0>", 2),
            ('a', "<41:61:0>", 1),
            ('\u{18}', "<58:18:8>", 1),
            ('\u{1b}', "<1b:1b:0>", 3),
            ('\u{3}', "<43:3:8>", 1),
        ];
        for (c, seen, times) in keys {
            pty.write(&char_input(c, false)).unwrap();
            wait_for(seen, times);
        }
    }
}
