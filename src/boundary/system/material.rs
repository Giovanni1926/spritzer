//! Prova dei link a porte locali nel materiale incollato (I-35): `TcpStream::connect_timeout`
//! dentro un thread, con un timeout breve, così un link a una porta chiusa non fa aspettare la
//! finestra del prompt.

use crate::entity::prompt::material::{LinkResult, LocalLink};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Attesa massima per un link locale (porta chiusa o host che non risponde).
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(250);

/// Prova un link locale: vero se la connessione TCP si apre entro `timeout`.
pub fn probe(link: &LocalLink, timeout: Duration) -> LinkResult {
    let host = if link.host.contains(':') { format!("[{}]", link.host) } else { link.host.clone() };
    let addr = format!("{host}:{}", link.port);
    let open = addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
        .is_some_and(|a| TcpStream::connect_timeout(&a, timeout).is_ok());
    LinkResult { url: link.url.clone(), host: link.host.clone(), port: link.port, open }
}

/// Prova tutti i link locali in sequenza.
pub fn probe_all(links: &[LocalLink], timeout: Duration) -> Vec<LinkResult> {
    links.iter().map(|l| probe(l, timeout)).collect()
}

/// Prova i link locali in un thread a parte e chiama `done` con gli esiti. Se il thread non
/// parte, chiama `done` subito con gli esiti delle prove in linea.
pub fn probe_all_async<F>(links: Vec<LocalLink>, timeout: Duration, done: F)
where
    F: FnOnce(Vec<LinkResult>) + Send + 'static,
{
    let links = Arc::new(links);
    let for_thread = Arc::clone(&links);
    let slot = Arc::new(Mutex::new(Some(done)));
    let slot_thread = Arc::clone(&slot);
    let spawned = std::thread::Builder::new().name("material-links".into()).spawn(move || {
        let results = probe_all(&for_thread, timeout);
        if let Some(f) = slot_thread.lock().ok().and_then(|mut g| g.take()) {
            f(results);
        }
    });
    if spawned.is_err() {
        if let Some(f) = slot.lock().ok().and_then(|mut g| g.take()) {
            f(probe_all(&links, timeout));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn local(port: u16) -> LocalLink {
        LocalLink { url: format!("http://127.0.0.1:{port}/ordini"), host: "127.0.0.1".into(), port }
    }

    #[test]
    fn porta_aperta_risponde() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().unwrap().port();
        let r = probe(&local(port), PROBE_TIMEOUT);
        assert!(r.open);
        assert_eq!(r.port, port);
    }

    #[test]
    fn porta_chiusa_non_risponde() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let r = probe(&local(port), Duration::from_millis(150));
        assert!(!r.open);
    }

    #[test]
    fn probe_all_async_manda_gli_esiti() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        probe_all_async(vec![local(port)], PROBE_TIMEOUT, move |results| {
            let _ = tx.send(results);
        });
        let results = rx.recv_timeout(Duration::from_secs(2)).expect("esiti");
        assert_eq!(results.len(), 1);
        assert!(results[0].open);
    }
}
