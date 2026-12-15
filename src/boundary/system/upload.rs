//! Invio dei file trascinati sui terminali SSH: un thread esegue gli invii della coda uno alla
//! volta (`scp` senza console) e sveglia la UI (`Wake::Upload`) a ogni cambio di stato. Il
//! thread esiste solo mentre ci sono invii in attesa.

use crate::boundary::platform::os::no_console;
use crate::control::input::{Wake, Waker};
use crate::entity::upload::{Item, Queue, Status, Summary};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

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
                    next
                };
                let Some((i, item)) = next else { break };
                waker.wake(Wake::Upload);
                let status = run(&item);
                if let Some(it) = queue.lock().unwrap().items.get_mut(i) {
                    it.status = status;
                }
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

    /// Click sul riepilogo finale: lo toglie. Vero se è stato tolto.
    pub fn dismiss(&self) -> bool {
        self.queue.lock().unwrap().dismiss()
    }
}

/// Esegue un invio e ne restituisce l'esito (l'errore è l'ultima riga di stderr).
fn run(item: &Item) -> Status {
    let out = no_console(&mut Command::new(&item.exe))
        .args(&item.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    match out {
        Ok(o) if o.status.success() => Status::Done,
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            let line = err.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("errore sconosciuto");
            Status::Failed(line.to_string())
        }
        Err(e) => Status::Failed(e.to_string()),
    }
}
