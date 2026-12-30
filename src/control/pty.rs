//! Terminali locali: processi avviati in una pseudo console (`boundary::platform::pty`) e coda
//! verso il thread UI.
//!
//! Per ogni pane ci sono due thread piccoli: un lettore che accoda l'output del programma in
//! [`Inbox`] e un "waiter" che segnala l'uscita del processo. La coda sveglia il thread UI
//! (`Wake::Pty`) quando passa da vuota a non vuota; il thread UI la svuota in un colpo solo.


use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use crate::control::input::{Wake, Waker};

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
    /// Sveglia il thread UI quando la coda passa da vuota a non vuota.
    waker: Waker,
}

impl Inbox {
    pub fn new(waker: Waker) -> Self {
        Self {
            queue: Mutex::new(Queue { items: VecDeque::new(), bytes: 0, closed: false }),
            space: Condvar::new(),
            waker,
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
        if wake {
            self.waker.wake(Wake::Pty);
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

    /// Scarta gli eventi in coda del pane `key`: il pane è stato chiuso e il suo id sta per
    /// tornare in uso, e l'uscita del vecchio processo non deve arrivare al nuovo.
    pub fn discard(&self, key: u32) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let mut freed = 0;
        q.items.retain(|(k, ev)| {
            if *k != key {
                return true;
            }
            if let Event::Output(d) = ev {
                freed += d.len();
            }
            false
        });
        q.bytes = q.bytes.saturating_sub(freed);
        drop(q);
        self.space.notify_all();
    }

    /// Prende al più `max` eventi dalla testa della coda e sblocca i lettori in attesa. La UI
    /// smaltisce così l'output a piccoli lotti dentro un tetto di tempo (src/control/app/panes.rs):
    /// ciò che resta in coda non si sposta.
    pub fn take(&self, max: usize) -> Vec<(u32, Event)> {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let n = max.min(q.items.len());
        let items: Vec<(u32, Event)> = q.items.drain(..n).collect();
        let bytes: usize = items.iter().map(|(_, ev)| if let Event::Output(d) = ev { d.len() } else { 0 }).sum();
        q.bytes = q.bytes.saturating_sub(bytes);
        drop(q);
        if n > 0 {
            self.space.notify_all();
        }
        items
    }

    /// Rimette in testa alla coda, nell'ordine in cui erano, gli eventi di un lotto preso con
    /// [`Inbox::take`] e non smaltito (tetto di tempo scaduto a metà lotto).
    pub fn put_back(&self, items: impl IntoIterator<Item = (u32, Event)>) {
        let items: Vec<(u32, Event)> = items.into_iter().collect();
        if items.is_empty() {
            return;
        }
        let bytes: usize = items.iter().map(|(_, ev)| if let Event::Output(d) = ev { d.len() } else { 0 }).sum();
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.closed {
            return;
        }
        q.bytes += bytes;
        for it in items.into_iter().rev() {
            q.items.push_front(it);
        }
    }

    /// Vero se in coda non c'è nulla.
    pub fn is_empty(&self) -> bool {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).items.is_empty()
    }

    /// Chiede alla UI un altro giro di smaltimento: i lettori svegliano solo quando la coda passa
    /// da vuota a non vuota, e chi lascia eventi in coda deve chiederlo da sé.
    pub fn rewake(&self) {
        self.waker.wake(Wake::Pty);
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
        let inbox = Inbox::new(Waker::default());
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

    /// Gli eventi rimessi in coda tornano davanti a quelli arrivati dopo, nello stesso ordine.
    #[test]
    fn put_back_keeps_order_before_new_events() {
        let inbox = Inbox::new(Waker::default());
        let stop = AtomicBool::new(false);
        for i in 0..4u8 {
            inbox.push(1, Event::Output(vec![i]), &stop);
        }
        // A lotti: il primo evento, poi due di cui uno torna in coda.
        assert!(!inbox.is_empty());
        assert!(matches!(inbox.take(1).as_slice(), [(1, Event::Output(d))] if d == &[0]));
        let mut items = inbox.take(2);
        let rest = items.split_off(1);
        inbox.push(1, Event::Output(vec![9]), &stop);
        inbox.put_back(rest);
        let bytes: Vec<u8> = inbox.drain().into_iter().map(|(_, ev)| if let Event::Output(d) = ev { d[0] } else { 255 }).collect();
        assert_eq!(bytes, [2, 3, 9]);
        assert!(inbox.is_empty() && inbox.take(4).is_empty());
        // Gli eventi di un pane chiuso si tolgono senza toccare quelli degli altri.
        inbox.push(1, Event::Output(vec![1]), &stop);
        inbox.push(2, Event::Output(vec![2]), &stop);
        inbox.push(1, Event::Exited(0), &stop);
        inbox.discard(1);
        let left = inbox.drain();
        assert!(matches!(left.as_slice(), [(2, Event::Output(d))] if d == &[2]));
        // Dopo la chiusura non rientra più niente.
        inbox.close();
        inbox.put_back(vec![(1, Event::Exited(0))]);
        assert!(inbox.drain().is_empty());
    }

    #[test]
    fn full_inbox_blocks_until_drained() {
        let inbox = Arc::new(Inbox::new(Waker::default()));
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
