//! Eventi in ingresso al controllo, indipendenti dalla piattaforma.
//!
//! L'adattatore della finestra (`boundary::platform::window`) traduce i messaggi del sistema
//! operativo in [`Event`] e li passa a un [`Handler`] (l'`App`); i thread di lavoro (PTY, git,
//! consumo, browser) svegliano il thread UI con un [`Waker`].
//!
//! Coordinate: pixel fisici dell'area client; la conversione in DIP la fa chi le riceve, che
//! conosce il DPI del renderer. Tasti: codici della tabella [`crate::entity::keymap::key`]
//! (numerazione dei virtual-key di Windows, che un port mappa dai propri codici).

use crate::entity::term::prompt::Signal;
use std::sync::Arc;

/// Modificatori premuti al momento dell'evento.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Tasto Windows / Command.
    pub meta: bool,
}

/// Delta di `WM_MOUSEHWHEEL` (positivo = destra) nella convenzione di Maiusc+rotella
/// (positivo = sinistra), usata da tutti i consumatori.
pub fn hwheel_delta(raw: i32) -> i32 {
    -raw
}

#[cfg(test)]
mod tests {
    #[test]
    fn hwheel_sign_matches_shift_wheel() {
        assert_eq!(super::hwheel_delta(120), -120, "destra = come Maiusc+rotella giù");
        assert_eq!(super::hwheel_delta(-120), 120);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// Motivo per cui un thread di lavoro sveglia il thread UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    /// Output o uscita di un processo in coda (`control::pty::Inbox`).
    Pty,
    /// Dati nuovi della barra o del pannello consumo.
    Usage,
    /// Fatti nuovi della sessione di destinazione (transcript degli agenti).
    SessionFacts,
    /// Risultati nuovi del thread git.
    Git,
    /// Rimozioni di worktree in attesa da elaborare.
    GitRemovals,
    /// Il browser di debug ha cambiato note, errori o visibilità.
    Browser,
    /// Un'immagine o un diagramma dell'anteprima Markdown è pronto (src/boundary/system/md_assets.rs).
    Assets,
    /// Il documento PDF o una sua pagina è pronto (src/boundary/system/pdf_assets.rs).
    Pdf,
    /// Sessioni degli agenti nuove per la sezione SESSIONI (src/boundary/system/sessions.rs).
    Sessions,
    /// Una risposta dell'API explorer è arrivata (src/boundary/system/api_client.rs).
    Api,
    /// File o cartelle creati, eliminati o rinominati nell'albero (src/boundary/system/fswatch.rs).
    Fs,
    /// Esito del controllo degli aggiornamenti (src/boundary/system/update.rs).
    Update,
    /// Cambio di stato nella coda degli invii SSH (src/boundary/system/upload.rs).
    Upload,
    /// Risultati nuovi di una query SQL (src/boundary/system/sql.rs).
    Sql,
    /// Una copia o uno spostamento di file dell'explorer è finito (src/boundary/system/file_ops.rs).
    Files,
    /// Stato o avanzamento di un indice di ricerca cambiato (src/boundary/system/index).
    Index,
    /// Risultati nuovi di Cerca nei file o del `Ctrl+Click` sui simboli (src/boundary/system/index).
    Search,
    /// Esito dei controlli dello stato delle integrazioni (src/boundary/system/integrations.rs).
    Integrations,
    /// Risposte nuove dei dizionari del controllo ortografico (src/boundary/system/spell.rs).
    Spelling,
    /// Risposte o stato nuovi del modello dell'analisi della prosa (src/boundary/system/prose).
    Prose,
    /// Eventi nuovi da una conversazione con un agente (src/boundary/system/agent_chat).
    Chat,
    /// Chiamata MCP di delega da una conversazione (src/boundary/cli/mcp/delegate.rs).
    Delegate,
    /// File di testo o diff finito di caricare in background (src/boundary/ui/explorer/file_load.rs).
    Editor,
}

/// Maniglia `Send` con cui un thread qualsiasi sveglia il thread UI. Quella vuota
/// (`Waker::default()`) non fa niente (test, nessuna finestra).
#[derive(Clone, Default)]
pub struct Waker(Option<Arc<dyn Fn(Wake) + Send + Sync>>);

impl Waker {
    pub fn new(f: impl Fn(Wake) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(f)))
    }

    pub fn wake(&self, w: Wake) {
        if let Some(f) = &self.0 {
            f(w);
        }
    }
}

/// Aggiornamento della composizione IME letto dalla piattaforma.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImeUpdate {
    /// Testo confermato da scrivere al terminale, se c'è.
    pub result: Option<String>,
    /// Testo in composizione.
    pub text: String,
    /// Attributi IME allineati ai caratteri (0 = input, 1 = convertito e selezionato, ...).
    pub attrs: Vec<u8>,
    /// Posizione del caret IME, in caratteri.
    pub caret: usize,
}

/// Evento in ingresso. Coordinate in pixel fisici dell'area client.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Wake(Wake),
    Timer(usize),
    /// Segnale di un hook di Claude Code (`spritzer.exe hook`) per un pane.
    Hook { pane: u32, sig: Signal },
    /// Avviso di un hook di Claude Code per un pane (non cambia lo stato dell'agente).
    HookNotice { pane: u32, notice: crate::boundary::cli::hook::Notice },
    /// Comando di avvio da riga di comando (JSON di `entity::cli_launch::Launch`) inviato da un
    /// altro processo `spritzer`.
    Launch(String),
    /// File o cartelle trascinati sulla finestra e rilasciati nel punto (x, y) in pixel client.
    DropFiles { x: i32, y: i32, paths: Vec<std::path::PathBuf> },
    Paint,
    /// Nuova dimensione dell'area client, in pixel.
    Resize { w: u32, h: u32 },
    DpiChanged(f32),
    /// La finestra ha preso (`true`) o perso il focus della tastiera.
    Focus(bool),
    ImeStart,
    ImeComposition(ImeUpdate),
    ImeEnd,
    /// Carattere UTF-16 consegnato dall'IME uno alla volta.
    ImeChar(u16),
    KeyDown { key: u16, mods: Mods },
    /// Tasto rilasciato (serve per `Ctrl`: il link sotto il mouse nell'editor SQL si spegne).
    KeyUp { key: u16, mods: Mods },
    /// Unità UTF-16 di un carattere digitato; `sys` = con Alt (menu di sistema).
    Char { unit: u16, sys: bool },
    MouseDown { button: MouseButton, x: i32, y: i32, double: bool, mods: Mods },
    MouseUp { button: MouseButton, x: i32, y: i32, mods: Mods },
    MouseMove { x: i32, y: i32, mods: Mods },
    /// Rotella verticale (`delta` in unità di 120 per scatto).
    Wheel { delta: i32, x: i32, y: i32, mods: Mods },
    /// Rotella orizzontale (touchpad, inclinazione della rotella). `delta` ha lo stesso segno
    /// di Maiusc+rotella: positivo = verso sinistra (vedi [`hwheel_delta`]).
    HWheel { delta: i32, x: i32, y: i32, mods: Mods },
    MouseLeave,
    /// Il mouse catturato è stato perso (Alt+Tab, popup...).
    CaptureLost,
    /// Che cursore mostrare nel punto (risposta [`Reply::Cursor`]).
    QueryCursor { x: i32, y: i32 },
    /// Impostazioni di sistema cambiate (`WM_SETTINGCHANGE`): l'app rilegge le animazioni.
    SettingsChanged,
    /// Richiesta di chiusura della finestra.
    Close,
    /// Inizio dello spostamento (o del ridimensionamento) della finestra con il ciclo modale del
    /// sistema: barra del titolo trascinata o [`Window::begin_move_drag`](crate::boundary::platform::window::Window::begin_move_drag).
    MoveStart,
    /// La finestra si sta spostando nel ciclo modale: posizione del mouse in pixel dello schermo.
    Moving { x: i32, y: i32 },
    /// Fine dello spostamento o del ridimensionamento; `canceled` = annullato con Esc (la
    /// finestra torna dov'era).
    MoveEnd { canceled: bool },
}

/// Forma del puntatore del mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    IBeam,
    SizeWE,
    SizeNS,
    /// Spostamento (quattro frecce): trascinamento di un terminale sopra un altro.
    Move,
}

/// Risposta del controllo a un evento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Gestito: la piattaforma non fa altro.
    Handled,
    /// Non gestito: comportamento predefinito della piattaforma.
    Default,
    /// Cursore da mostrare (risposta a [`Event::QueryCursor`]).
    Cursor(CursorKind),
}

/// Chi riceve gli eventi della finestra (l'`App`).
pub trait Handler {
    fn handle(&mut self, ev: Event) -> Reply;
    /// Fine del ciclo di eventi: libera processi e risorse.
    fn shutdown(&mut self);
}
