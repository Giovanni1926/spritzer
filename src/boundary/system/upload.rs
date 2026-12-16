//! Invio dei file trascinati sui terminali SSH: un thread esegue gli invii della coda uno alla
//! volta (`scp` senza console) e sveglia la UI (`Wake::Upload`) a ogni cambio di stato. Il
//! thread esiste solo mentre ci sono invii in attesa.

use crate::boundary::platform::os::no_console;
use crate::control::input::{Wake, Waker};
use crate::entity::upload::{Item, Queue, Status, Summary};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Ogni quanto si guarda se `scp` è finito o la coda è stata svuotata.
const POLL: Duration = Duration::from_millis(100);

pub struct Uploader {
    waker: Waker,
    queue: Arc<Mutex<Queue>>,
    /// Un thread sta lavorando la coda.
    busy: Arc<Mutex<bool>>,
}

impl Uploader {
    pub fn new(waker: Waker) -> Self {
        Self { waker, queue: Arc::default(), busy: Arc::default() }
    }

    /// Accoda gli invii e avvia il thread se non c'è. Una coda finita (riepilogo mostrato)
    /// lascia il posto ai nuovi invii.
    pub fn enqueue(&self, items: Vec<Item>) {
        {
            let mut q = self.queue.lock().unwrap();
            q.dismiss();
            q.items.extend(items);
        }
        self.waker.wake(Wake::Upload);
        let mut busy = self.busy.lock().unwrap();
        if *busy {
            return;
        }
        *busy = true;
        let (queue, flag, waker) = (self.queue.clone(), self.busy.clone(), self.waker.clone());
        let spawned = std::thread::Builder::new().name("upload".into()).stack_size(256 * 1024).spawn(move || {
            loop {
                let next = {
                    let mut q = queue.lock().unwrap();
                    let next = q.start_next();
                    if next.is_none() {
                        // Coda vuota: il thread finisce (sotto il lock, così `enqueue` lo riavvia).
                        *flag.lock().unwrap() = false;
                    }
                    next.map(|n| (q.epoch, n))
                };
                let Some((epoch, (i, item))) = next else { break };
                waker.wake(Wake::Upload);
                let status = run(&item, || queue.lock().unwrap().epoch != epoch);
                queue.lock().unwrap().finish(epoch, i, status);
                waker.wake(Wake::Upload);
            }
        });
        if spawned.is_err() {
            *busy = false;
        }
    }

    pub fn summary(&self) -> Option<Summary> {
        self.queue.lock().unwrap().summary()
    }

    /// Righe per il tooltip: un file per riga con l'esito (al massimo `max`).
    pub fn lines(&self, max: usize) -> Vec<(String, Status, String)> {
        let q = self.queue.lock().unwrap();
        q.items.iter().take(max).map(|it| (it.name.clone(), it.status.clone(), it.dest.clone())).collect()
    }

    /// Svuota la coda: toglie i file in attesa e ferma l'invio in corso.
    pub fn clear(&self) {
        self.queue.lock().unwrap().clear();
    }

    /// Click sul riepilogo finale: lo toglie. Vero se è stato tolto.
    pub fn dismiss(&self) -> bool {
        self.queue.lock().unwrap().dismiss()
    }
}

/// Esegue un invio e ne restituisce l'esito (l'errore è l'ultima riga di stderr). Se `stop` diventa
/// vera termina `scp` (il file può restare a metà sulla macchina remota).
fn run(item: &Item, stop: impl Fn() -> bool) -> Status {
    let child = no_console(&mut Command::new(&item.exe))
        .args(&item.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return Status::Failed(e.to_string()),
    };
    // stderr in un thread: se si riempisse, `scp` aspetterebbe che qualcuno lo legga.
    let reader = child.stderr.take().and_then(|mut e| {
        let read = move || {
            let mut v = Vec::new();
            let _ = e.read_to_end(&mut v);
            v
        };
        std::thread::Builder::new().name("upload-err".into()).stack_size(64 << 10).spawn(read).ok()
    });
    let ended = loop {
        match child.try_wait() {
            Ok(None) if stop() => {
                let _ = child.kill();
                let _ = child.wait();
                // Il lettore finisce da solo quando si chiude anche l'`ssh` avviato da `scp`.
                return Status::Failed(String::new());
            }
            Ok(None) => std::thread::sleep(POLL),
            Ok(Some(s)) => break Ok(s),
            Err(e) => break Err(e),
        }
    };
    match ended {
        Ok(s) if s.success() => Status::Done,
        Ok(_) => {
            let err = reader.and_then(|r| r.join().ok()).unwrap_or_default();
            let err = String::from_utf8_lossy(&err);
            let line = err.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("errore sconosciuto");
            Status::Failed(line.to_string())
        }
        Err(e) => Status::Failed(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn cmd(line: &str) -> Item {
        Item { name: "x".into(), dest: "web:".into(), bytes: 0, exe: "cmd.exe".into(), args: vec!["/d".into(), "/c".into(), line.into()], status: Status::Running }
    }

    #[test]
    fn run_reports_and_stops() {
        assert_eq!(run(&cmd("exit 0"), || false), Status::Done);
        assert_eq!(run(&cmd("echo negato 1>&2& exit 1"), || false), Status::Failed("negato".into()));
        let t = Instant::now();
        assert!(matches!(run(&cmd("ping -n 20 127.0.0.1 >nul"), || t.elapsed() > Duration::from_millis(300)), Status::Failed(_)));
        assert!(t.elapsed() < Duration::from_secs(10), "l'invio fermato non si aspetta");
    }
}
