//! Invio delle richieste dell'API explorer fuori dal thread UI.
//!
//! [`start`] fa partire un thread per la richiesta e restituisce un numero di generazione; quando
//! la risposta arriva il thread la mette in uno slot e sveglia la UI (`Wake::Api`), che la prende
//! con [`take`]. [`cancel`] scarta il risultato di una generazione (il thread finisce da solo:
//! WinHTTP non si interrompe, la risposta viene ignorata).

use crate::boundary::platform::http::{self, Call, Reply};
use crate::control::input::{Wake, Waker};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

pub use http::Call as Request;

/// Timeout predefinito di una richiesta.
pub const TIMEOUT_MS: u32 = 60_000;
/// Corpo massimo letto (oltre, errore).
pub const MAX_BYTES: usize = 64 << 20;

static NEXT: AtomicU64 = AtomicU64::new(1);
/// Generazioni in corso (quelle annullate non ci sono più).
static PENDING: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static DONE: LazyLock<Mutex<HashMap<u64, Result<Reply, String>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static WAKER: OnceLock<Waker> = OnceLock::new();

/// Da chiamare una volta all'avvio: chi svegliare quando una risposta è pronta.
pub fn init(waker: Waker) {
    let _ = WAKER.set(waker);
}

/// Richiesta con i valori predefiniti (timeout, redirect seguiti, limite del corpo).
pub fn call(method: &str, url: &str, headers: Vec<(String, String)>, body: Vec<u8>) -> Call {
    Call { method: method.into(), url: url.into(), headers, body, timeout_ms: TIMEOUT_MS, follow_redirects: true, max_bytes: MAX_BYTES }
}

/// Invia `call` su un thread a parte; restituisce la generazione da passare a [`take`].
pub fn start(call: Call) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    PENDING.lock().unwrap().insert(id);
    let spawned = std::thread::Builder::new().name("api-call".into()).spawn(move || {
        let res = http::send(&call);
        if PENDING.lock().unwrap().remove(&id) {
            DONE.lock().unwrap().insert(id, res);
            if let Some(w) = WAKER.get() {
                w.wake(Wake::Api);
            }
        }
    });
    if spawned.is_err() {
        PENDING.lock().unwrap().remove(&id);
        DONE.lock().unwrap().insert(id, Err("impossibile avviare la richiesta".into()));
    }
    id
}

/// Risultato della generazione `id`, se è arrivato (una volta sola).
pub fn take(id: u64) -> Option<Result<Reply, String>> {
    DONE.lock().unwrap().remove(&id)
}

/// Scarta la risposta della generazione `id` (pulsante «Annulla», pannello chiuso).
pub fn cancel(id: u64) {
    PENDING.lock().unwrap().remove(&id);
    DONE.lock().unwrap().remove(&id);
}
