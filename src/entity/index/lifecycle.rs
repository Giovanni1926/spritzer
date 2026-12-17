//! Politica pura del ciclo di vita degli indici, uno per workspace (piano §4-ter e §4-quater):
//! conteggio dei riferimenti per cartella, coda dei lavori pesanti (uno solo alla volta in tutta
//! l'app, precedenza al workspace attivo, un lavoro iniziato non si butta), scarico dalla RAM
//! dopo [`UNLOAD_AFTER_SECS`] di inattività, pulizia dei `.spx` non usati da [`STALE_DAYS`].
//!
//! Il motore (`boundary::system::index`) gli passa eventi e istanti e ne esegue le decisioni.
//!
//! Ondata 1, agente 1e.

/// Indice non attivo da così tanto: si scaricano TOC e `FileTable` (resta il `.spx`).
pub const UNLOAD_AFTER_SECS: u64 = 10 * 60;
/// `.spx` non aperti da così tanto (o di cartelle sparite) si cancellano.
pub const STALE_DAYS: u64 = 30;

/// Chiave di un indice: percorso canonico della cartella del workspace, confrontato senza
/// distinguere maiuscole su Windows.
pub type Root = String;

/// Eventi dal resto dell'app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Un workspace su questa cartella si è aperto (anche al ripristino all'avvio).
    Open(Root),
    /// Un workspace su questa cartella si è chiuso.
    Close(Root),
    /// Workspace attivo cambiato (`None` = nessuno).
    Active(Option<Root>),
    /// Il `.spx` della cartella c'è ed è valido / manca o è da rifare.
    Loaded { root: Root, ok: bool },
    /// Lavoro pesante finito (costruzione o compattazione).
    JobDone(Root),
    /// Tempo che passa (secondi monotoni).
    Tick(u64),
}

/// Decisioni per il motore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Leggi in background TOC e `FileTable` e riconcilia `(mtime, size)`.
    Load(Root),
    /// Avvia la prima indicizzazione (o la ricostruzione).
    Build(Root),
    /// Fondi overlay e base.
    Compact(Root),
    /// Libera la RAM dell'indice (il file resta).
    Unload(Root),
    /// Annulla i lavori e dimentica la cartella (nessun workspace la usa più).
    Release(Root),
}

/// Stato della politica.
#[derive(Clone, Debug, Default)]
pub struct Policy {}

impl Policy {
    /// Applica un evento e restituisce le azioni da eseguire, in ordine.
    pub fn feed(&mut self, input: Input) -> Vec<Action> {
        let _ = input;
        Vec::new()
    }
}

/// Stessa cartella? (Windows: senza distinguere maiuscole, separatori `\` e `/` uguali, senza
/// separatore finale.)
pub fn same_root(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}
