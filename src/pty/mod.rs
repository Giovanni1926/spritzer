//! Terminali locali: processi avviati in una ConPTY ([`conpty`]) e coda verso il thread UI.
//!
//! Per ogni pane ci sono due thread piccoli: un lettore che accoda l'output del programma in
//! [`Inbox`] e un "waiter" che segnala l'uscita del processo. La coda sveglia la finestra con
//! `PostMessageW` quando passa da vuota a non vuota; il thread UI la svuota in un colpo solo.

pub mod conpty;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Cosa arriva da un pane.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// Byte prodotti dal programma.
    Output(Vec<u8>),
    /// Il processo è terminato con questo codice di uscita.
    Exited(u32),
}

/// Oltre questa quantità di output in coda i lettori aspettano che la UI la svuoti
/// (sostituisce il controllo di flusso a crediti che faceva hc).
const MAX_QUEUED: usize = 4 << 20;
/// Attesa massima di un lettore con la coda piena. Evita un blocco reciproco se la UI è
/// ferma a scrivere input in un pane la cui console aspetta che il suo output sia letto.
const MAX_WAIT: Duration = Duration::from_secs(1);

struct Queue {
    items: VecDeque<(u32, Event)>,
    bytes: usize,
    closed: bool,
}

/// Coda condivisa tra i thread dei pane e il thread UI.
pub struct Inbox {
    queue: Mutex<Queue>,
    space: Condvar,
    /// Finestra da svegliare (0 = nessuna, nei test) e messaggio da inviarle.
    hwnd: isize,
    msg: u32,
}

impl Inbox {
    pub fn new(hwnd: Option<HWND>, msg: u32) -> Self {
        Self {
            queue: Mutex::new(Queue { items: VecDeque::new(), bytes: 0, closed: false }),
            space: Condvar::new(),
            hwnd: hwnd.map_or(0, |h| h.0 as isize),
            msg,
        }
    }

    /// Accoda un evento del pane `key`. Se la coda è piena aspetta (al più [`MAX_WAIT`]), a
    /// meno che il pane non sia in chiusura (`stop`) o l'intera coda chiusa: in quei casi
    /// l'evento si scarta.
    pub fn push(&self, key: u32, ev: Event, stop: &AtomicBool) {
        let deadline = std::time::Instant::now() + MAX_WAIT;
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        while q.bytes > MAX_QUEUED && !q.closed && !stop.load(Ordering::Relaxed) && std::time::Instant::now() < deadline {
            q = self.space.wait_timeout(q, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
        if q.closed || stop.load(Ordering::Relaxed) {
            return;
        }
        if let Event::Output(data) = &ev {
            q.bytes += data.len();
        }
        let wake = q.items.is_empty();
        q.items.push_back((key, ev));
        drop(q);
        if wake && self.hwnd != 0 {
            // SAFETY: PostMessageW è sicura da qualsiasi thread; se la finestra non esiste più
            // la chiamata fallisce senza effetti.
            let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as _)), self.msg, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Prende tutto ciò che è in coda e sblocca i lettori in attesa.
    pub fn drain(&self) -> Vec<(u32, Event)> {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.bytes = 0;
        let items = q.items.drain(..).collect();
        drop(q);
        self.space.notify_all();
        items
    }

    /// Chiusura dell'app: da qui in poi gli eventi si scartano e nessun lettore resta bloccato.
    pub fn close(&self) {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.space.notify_all();
    }
}

/// Cerca un eseguibile nelle cartelle del PATH.
pub fn find_in_path(exe: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(exe)).find(|p| p.is_file())
}

/// Shell predefinita: PowerShell 7 (`pwsh.exe`) se è nel PATH, altrimenti Windows PowerShell.
pub fn default_shell() -> String {
    let exe = if find_in_path("pwsh.exe").is_some() { "pwsh.exe" } else { "powershell.exe" };
    format!("{exe} -NoLogo")
}

/// Riga di comando che esegue `command` con `cmd.exe /d /s /c`, così funzionano anche gli
/// shim `.cmd` di npm (claude, codex). Con `/s` cmd toglie solo le virgolette esterne.
pub fn cmd_line(command: &str) -> String {
    let comspec = std::env::var("COMSPEC").ok().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "cmd.exe".into());
    let comspec = if comspec.contains(' ') && !comspec.starts_with('"') { format!("\"{comspec}\"") } else { comspec };
    format!("{comspec} /d /s /c \"{command}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn inbox_keeps_order_and_drops_after_stop() {
        let inbox = Inbox::new(None, 0);
        let live = AtomicBool::new(false);
        let stopped = AtomicBool::new(true);
        inbox.push(1, Event::Output(b"ab".to_vec()), &live);
        inbox.push(2, Event::Output(b"zz".to_vec()), &stopped);
        inbox.push(1, Event::Exited(0), &live);
        assert_eq!(inbox.drain(), vec![(1, Event::Output(b"ab".to_vec())), (1, Event::Exited(0))]);
        assert!(inbox.drain().is_empty());
        inbox.close();
        inbox.push(1, Event::Exited(3), &live);
        assert!(inbox.drain().is_empty());
    }

    #[test]
    fn full_inbox_blocks_until_drained() {
        let inbox = Arc::new(Inbox::new(None, 0));
        let live = Arc::new(AtomicBool::new(false));
        inbox.push(1, Event::Output(vec![0; MAX_QUEUED + 1]), &live);
        let (i2, l2) = (inbox.clone(), live.clone());
        let t = std::thread::spawn(move || i2.push(1, Event::Output(b"x".to_vec()), &l2));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!t.is_finished(), "il lettore deve aspettare");
        assert_eq!(inbox.drain().len(), 1);
        t.join().unwrap();
        assert_eq!(inbox.drain(), vec![(1, Event::Output(b"x".to_vec()))]);
    }

    #[test]
    fn cmd_line_wraps_command() {
        let l = cmd_line("claude --continue");
        assert!(l.ends_with(" /d /s /c \"claude --continue\""), "{l}");
    }
}
