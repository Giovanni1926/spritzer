//! Adattatori della piattaforma. Ogni sistema operativo ha il suo modulo; il resto dell'app
//! usa solo i moduli neutri riesportati qui sotto, mai `win32` direttamente.
//!
//! Contratto per un nuovo backend (macOS, Linux): fornire moduli con la stessa API pubblica.
//! - [`gfx`]: `Renderer` (font, metriche cella, frame), `Draw` (primitive in DIP con
//!   colori `entity::geom::Color`), `Font`, `TextLayout`/`TextRun`; `Overlay` (disegno trasparente
//!   sopra tutte le finestre, che mouse e tastiera attraversano: `show` in una `Area` in pixel dello
//!   schermo, `hide`).
//! - [`window`]: `run` (ciclo eventi → `control::input::Handler`), `Window` (ridisegno,
//!   timer, cattura del mouse, titolo, IME, dialoghi; finestre secondarie con
//!   `Window::create_secondary`/`destroy`), `event_window` (finestra dell'evento in gestione), `mods`,
//!   `ctrl_held` (`Ctrl` fisico, per i rilasci da altre applicazioni).
//!   Docking col mouse: `Window::begin_move_drag` (la finestra segue il mouse col tasto premuto,
//!   come trascinata per la barra del titolo), `move_client_to`, `set_opacity`,
//!   `screen_to_client_dip`/`client_dip_to_screen`, `client_to_screen` (pixel), `shows_at` (in quel
//!   punto dello schermo si vede questa finestra), `cursor_screen_pos`; lo spostamento di una
//!   finestra col ciclo del sistema arriva come `Event::MoveStart`, `Event::Moving` (mouse in
//!   pixel dello schermo) e `Event::MoveEnd { canceled }` (Esc). `Window::caret_blink_ms()` dà la
//!   durata di una fase del cursore lampeggiante secondo il sistema (`None` = non lampeggiare).
//!   Barra del titolo disegnata dall'app nella finestra principale (niente didascalia di
//!   sistema): `Window::set_title_zones(entity::titlebar::TitleZones)` riceve dopo ogni disegno
//!   gli spazi che trascinano la finestra (doppio clic: ingrandisci; tasto destro: menu di
//!   sistema), l'icona (menu di sistema) e i tre controlli, che la finestra esegue da sé;
//!   `TitleZones::hit` dice cosa c'è in un punto (bordo in alto che ridimensiona solo da non
//!   ingrandita). `Window::caption_state()` dà controllo sotto il mouse e premuto, finestra
//!   ingrandita e attiva (con un ridisegno quando cambiano); `Window::title()` il titolo;
//!   `Window::set_border_color` il colore del filo attorno alla finestra (può non fare nulla);
//!   `Window::set_visible(bool)` nasconde e rimostra la finestra (la cattura di una regione la
//!   nasconde prima di fotografare lo schermo).
//!   `Window::animations_enabled()` dice se le animazioni di sistema sono accese
//!   (`SPI_GETCLIENTAREAANIMATION`, da rileggere a `Event::SettingsChanged`).
//!   Le finestre secondarie tengono la cornice di sistema.
//! - [`capture`]: cattura di una regione dello schermo per gli allegati del prompt:
//!   `select_region() -> Result<Option<Raster>, String>` apre un overlay modale su tutto lo
//!   schermo virtuale (schermo fotografato e attenuato fuori dalla selezione, trascinamento col
//!   tasto sinistro, `Esc` annulla, ritorna il ritaglio in BGRA premoltiplicato opaco; `None` se
//!   annullato; chi chiama nasconde prima la propria finestra con `Window::set_visible(false)`);
//!   `save_png(path, &Raster) -> Result<usize, String>` scrive il PNG in modo atomico (cartelle
//!   create se mancano, stessa codifica di entity).
//! - [`pty`]: processi in una pseudo console (`Pty`, `Spawn`, `Job`).
//! - [`child`]: processi senza console con stdin, stdout e stderr collegati a pipe
//!   (`spawn(&Spec, Option<&pty::Job>) -> Child`), per i programmi che parlano a righe. `Child`
//!   ha le tre pipe e un `Arc<Proc>`: `wait` (con o senza limite di tempo) e `kill_tree`, che
//!   termina anche tutti i processi discendenti. Muoiono con l'app.
//! - [`clipboard`]: testo negli appunti.
//! - [`browser`]: pannello del browser di debug.
//! - [`sound`]: suoni di notifica.
//! - [`http`]: richieste HTTP(S) bloccanti, da thread in background: `send(&Call) -> Reply`
//!   generica (metodo, header, corpo, header di risposta, qualunque stato) e `get(url, max_bytes,
//!   timeout_ms)` per scaricare risorse.
//! - [`secrets`]: segreti dell'utente (password delle connessioni SQL) `get`/`set`/`delete`
//!   in un archivio cifrato del sistema (Gestione credenziali, Keychain, Secret Service).
//! - [`dpapi`]: `seal(&str) -> Option<String>` / `unseal`: cifra un testo per l'utente corrente
//!   (base64 del blob DPAPI su Windows; Keychain/libsecret altrove), per i segreti in config.toml.
//! - [`os`]: processi senza console (`no_console`, `raw_arg`), albero dei processi
//!   (`process_tree`, `process_trees_info` con `ProcessInfo` = pid, genitore, nome e riga di
//!   comando; `process_command_line` per la riga di comando di un solo processo), fuso orario,
//!   programmi installati, canale degli hook, verifica di un lock di sistema su un file
//!   (`is_file_locked`, apertura in scrittura senza condivisione / `LockFileEx` non bloccante),
//!   apertura di un file che gli altri possono solo leggere (`open_exclusive`),
//!   apertura di un file che gli altri possono solo leggere (`open_exclusive`),
//!   priorità di CPU bassa del thread corrente (`set_low_priority`, per l'indice di ricerca;
//!   l'I/O resta a priorità normale) e priorità di I/O di un file aperto
//!   (`set_file_io_priority(&File, IoPriority)` con `Normal`/`Low`/`VeryLow`, per
//!   l'indicizzazione gentile).
//! - [`watch`]: osservatore di una cartella e delle sottocartelle (`watch(dir, callback) ->
//!   Option<Watch>`, fermato quando `Watch` viene distrutto): percorsi creati, eliminati, rinominati.
//! - [`pdf`]: lettura di documenti PDF in sola lettura: `Document::open(path, password)` apre il
//!   file (bloccante, da usare fuori dal thread UI; `Some(password)` per i documenti protetti),
//!   `page_count`/`pages`/`page_size` danno numero e dimensioni DIP delle pagine,
//!   `render_page(index, width, height) -> Result<Raster, String>` renderizza una pagina in BGRA
//!   premoltiplicato opaco alla dimensione richiesta; niente testo (le pagine sono immagini).
//!   `Document` è `Send + Sync`, chiude i propri handle WinRT all'uscita e non espone tipi WinRT.

#[cfg(windows)]
mod win32;

#[cfg(windows)]
pub use win32::{browser, capture, child, clipboard, conn_registry, conpty as pty, dpapi, http, os, pdf, render as gfx, sandbox, secrets, sound, watch, window};

#[cfg(not(windows))]
compile_error!(
    "spritzer: nessun adattatore di piattaforma per questo sistema. Aggiungere un modulo accanto a \
     `win32` con la stessa API (vedi il contratto sopra) e riesportarlo qui."
);
