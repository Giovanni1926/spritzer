//! Lavori lenti della scheda «SQL» (enumerazione ODBC, file degli agenti, `claude mcp`), ognuno su
//! un thread: la UI viene svegliata con `Wake::Sql` e prende gli esiti con [`Jobs::next`].

use crate::boundary::cli::sql_mcp::Agent;
use crate::boundary::system::sql::DataSource;
use crate::control::input::{Wake, Waker};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Quello che si legge dal sistema per la scheda.
pub(super) struct System {
    pub drivers: Result<Vec<String>, String>,
    pub dsns: Result<Vec<DataSource>, String>,
    /// Registrazioni dell'MCP, nell'ordine di `Agent::ALL`.
    pub mcp: [bool; 3],
}

enum Done {
    /// `epoch`: registrazioni MCP concluse quando è partita la lettura.
    System { epoch: u32, data: System },
    Mcp { line: String, status: [bool; 3] },
}

/// Esito da applicare alla scheda.
pub(super) enum Arrived {
    /// `mcp_fresh`: nessuna registrazione si è sovrapposta alla lettura; `again`: nel frattempo ne
    /// è stata chiesta un'altra.
    System { data: System, mcp_fresh: bool, again: bool },
    Mcp { line: String, status: [bool; 3] },
}

pub(super) struct Jobs {
    tx: Sender<Done>,
    rx: Receiver<Done>,
    reading: bool,
    again: bool,
    /// Registrazione (`true`) o rimozione in corso.
    mcp: Option<(Agent, bool)>,
    epoch: u32,
}

impl Default for Jobs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self { tx, rx, reading: false, again: false, mcp: None, epoch: 0 }
    }
}

impl Jobs {
    /// Esegue `work` su un thread; `false` se il thread non parte.
    fn spawn(&self, waker: Waker, work: impl FnOnce() -> Done + Send + 'static) -> bool {
        let tx = self.tx.clone();
        std::thread::Builder::new()
            .name("sql-settings".into())
            .spawn(move || {
                let _ = tx.send(work());
                waker.wake(Wake::Sql);
            })
            .is_ok()
    }

    /// Legge il sistema; con una lettura già in corso se ne fa un'altra quando quella finisce.
    pub fn read(&mut self, waker: Waker, work: impl FnOnce() -> System + Send + 'static) {
        if self.reading {
            self.again = true;
            return;
        }
        let epoch = self.epoch;
        self.reading = self.spawn(waker, move || Done::System { epoch, data: work() });
    }

    /// Avvia registrazione o rimozione; `false` se una è già in corso (non parte due volte).
    pub fn mcp(&mut self, waker: Waker, agent: Agent, add: bool, work: impl FnOnce() -> (String, [bool; 3]) + Send + 'static) -> bool {
        if self.mcp.is_some() {
            return false;
        }
        let started = self.spawn(waker, move || {
            let (line, status) = work();
            Done::Mcp { line, status }
        });
        self.mcp = started.then_some((agent, add));
        started
    }

    pub fn mcp_busy(&self) -> Option<(Agent, bool)> {
        self.mcp
    }

    /// Prossimo esito arrivato.
    pub fn next(&mut self) -> Option<Arrived> {
        Some(match self.rx.try_recv().ok()? {
            Done::System { epoch, data } => {
                self.reading = false;
                let mcp_fresh = epoch == self.epoch && self.mcp.is_none();
                Arrived::System { data, mcp_fresh, again: std::mem::take(&mut self.again) }
            }
            Done::Mcp { line, status } => {
                self.mcp = None;
                self.epoch += 1;
                Arrived::Mcp { line, status }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn system() -> System {
        System { drivers: Ok(Vec::new()), dsns: Ok(Vec::new()), mcp: [false; 3] }
    }

    fn waker() -> (Waker, Receiver<Wake>) {
        let (tx, rx) = channel();
        (Waker::new(move |w| { let _ = tx.send(w); }), rx)
    }

    #[test]
    fn mcp_starts_once_and_outdates_the_read_in_flight() {
        let (waker, woken) = waker();
        let wait = || woken.recv_timeout(Duration::from_secs(30)).expect("risveglio");
        let mut jobs = Jobs::default();
        let (go, gate) = channel::<()>();
        jobs.read(waker.clone(), move || {
            let _ = gate.recv();
            system()
        });
        // Una seconda richiesta non lancia un altro thread.
        jobs.read(waker.clone(), || panic!("lettura doppia"));
        assert!(jobs.mcp(waker.clone(), Agent::Claude, true, || ("fatto".into(), [true, false, false])));
        assert!(!jobs.mcp(waker.clone(), Agent::Codex, false, || panic!("comando doppio")));
        assert_eq!(jobs.mcp_busy(), Some((Agent::Claude, true)));
        assert_eq!(wait(), Wake::Sql);
        assert!(matches!(jobs.next(), Some(Arrived::Mcp { status: [true, false, false], .. })));
        assert_eq!(jobs.mcp_busy(), None);
        go.send(()).unwrap();
        wait();
        let Some(Arrived::System { mcp_fresh, again, .. }) = jobs.next() else { panic!("lettura") };
        assert!(!mcp_fresh, "letto prima della registrazione");
        assert!(again);
        jobs.read(waker, system);
        wait();
        assert!(matches!(jobs.next(), Some(Arrived::System { mcp_fresh: true, again: false, .. })));
        assert!(jobs.next().is_none());
    }
}
