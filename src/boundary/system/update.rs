//! Avviso di nuova versione: un thread legge `SHA256SUMS.txt` dell'ultima release su GitHub
//! (lo stesso file di `install.ps1`, niente API e niente limiti di richieste) poco dopo l'avvio e
//! poi ogni 24 ore; se la versione è più recente di quella dell'eseguibile sveglia la UI
//! (`Wake::Update`). Senza rete o con GitHub irraggiungibile non succede nulla.
//!
//! L'installazione la fa `install.ps1` della release (download, verifica SHA-256, copia dei soli
//! file del programma): una finestra PowerShell attende la chiusura di spritzer, lo esegue e
//! riapre spritzer. L'aggiornamento non pulisce i dati dell'utente e non invoca
//! `uninstall.ps1 -Purge`; solo la compatibilità del formato `.spx` può far rimuovere, all'avvio,
//! gli indici di una versione precedente (vedi `boundary::system::index::store::purge_incompatible`).

use crate::boundary::platform::http;
use crate::control::input::{Wake, Waker};
use crate::entity::update;
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const REPO: &str = "Giovanni1926/spritzer";
/// Attesa prima del primo controllo (l'avvio resta leggero).
const FIRST_DELAY: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Versione dell'eseguibile in esecuzione.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
struct State {
    enabled: bool,
    /// Versione più recente trovata (solo se è più nuova di [`CURRENT`]).
    available: Option<String>,
    /// Controllo chiesto subito (riattivazione dalle impostazioni).
    kick: bool,
}

pub struct Checker {
    shared: Arc<(Mutex<State>, Condvar)>,
}

impl Checker {
    /// Avvia il thread di controllo (fermo finché `enabled` è falso).
    pub fn new(waker: Waker, enabled: bool) -> Self {
        let shared = Arc::new((Mutex::new(State { enabled, ..Default::default() }), Condvar::new()));
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("update".into()).stack_size(256 * 1024).spawn(move || run(&s, &waker));
        Self { shared }
    }

    /// Attiva o disattiva il controllo; riattivandolo si controlla subito.
    pub fn set_enabled(&self, on: bool) {
        let (lock, cv) = &*self.shared;
        let mut s = lock.lock().unwrap();
        if on && !s.enabled {
            s.kick = true;
        }
        s.enabled = on;
        if !on {
            s.available = None;
        }
        cv.notify_all();
    }

    /// Versione nuova disponibile, se c'è.
    pub fn available(&self) -> Option<String> {
        let s = self.shared.0.lock().unwrap();
        s.available.clone().filter(|_| s.enabled)
    }
}

fn run(shared: &(Mutex<State>, Condvar), waker: &Waker) {
    let (lock, cv) = shared;
    let mut wait = FIRST_DELAY;
    loop {
        {
            let mut s = lock.lock().unwrap();
            let (g, _) = cv.wait_timeout_while(s, wait, |s| !s.kick).unwrap();
            s = g;
            s.kick = false;
            if !s.enabled {
                // Disattivato: si dorme finché non viene riattivato.
                drop(cv.wait_while(s, |s| !s.kick).unwrap());
                wait = Duration::ZERO;
                continue;
            }
        }
        wait = EVERY;
        let Some(latest) = latest() else { continue };
        if !update::newer(&latest, CURRENT) {
            continue;
        }
        let mut s = lock.lock().unwrap();
        if s.enabled && s.available.as_deref() != Some(latest.as_str()) {
            s.available = Some(latest);
            drop(s);
            waker.wake(Wake::Update);
        }
    }
}

/// Versione dell'ultima release pubblicata su GitHub.
fn latest() -> Option<String> {
    let url = format!("https://github.com/{REPO}/releases/latest/download/SHA256SUMS.txt");
    let r = http::get(&url, 64 * 1024, 15_000).ok()?;
    update::version_in_sums(&String::from_utf8_lossy(&r.body))
}

/// Apre una finestra PowerShell che attende l'uscita di questo processo, installa `version` con
/// `install.ps1` della release e riapre spritzer. Chi chiama poi chiude l'app.
pub fn start_install(version: &str) -> Result<(), String> {
    if update::parse(version).is_none() {
        return Err(format!("versione non valida: {version}"));
    }
    let pid = std::process::id();
    let script = format!(
        "$Host.UI.RawUI.WindowTitle = 'Spritzer: aggiornamento a {version}'; \
         Write-Host 'Attendo la chiusura di Spritzer...'; \
         Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         try {{ \
           [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; \
           $s = Invoke-RestMethod -UseBasicParsing 'https://github.com/{REPO}/releases/download/v{version}/install.ps1'; \
           & ([scriptblock]::Create($s)) -Version '{version}'; \
           $exe = Join-Path $env:LOCALAPPDATA 'Programs\\spritzer\\spritzer.exe'; \
           if (Test-Path $exe) {{ Start-Process $exe }}; \
           Start-Sleep -Seconds 3 \
         }} catch {{ Write-Host $_ -ForegroundColor Red; Read-Host 'Aggiornamento non riuscito. Invio per chiudere' }}"
    );
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script]);
    crate::boundary::platform::os::new_console(&mut cmd).spawn().map(|_| ()).map_err(|e| e.to_string())
}
