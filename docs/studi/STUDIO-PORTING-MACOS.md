# Studio: porting di Spritzer su macOS

Data: 2026-12-28. Esito: **fattibile senza cambiare architettura**. Il codice che conosce Windows
sta quasi tutto in `src/boundary/platform/win32` (circa 12.000 righe su 229.000): il port è un
secondo adattatore `src/boundary/platform/macos` con la stessa API. Il lavoro vero però non è solo
l'adattatore: il contratto di oggi lascia passare alcuni tipi e alcune convenzioni di Windows, e
fuori da `platform` ci sono cartelle, shell, scorciatoie e icone pensate per Windows.

Questo documento è la guida di lavoro del port: cosa c'è oggi, cosa va deciso, come si traduce
ogni modulo, cosa va sistemato prima, in che ordine procedere e cosa resta da verificare su un Mac.

Limite dello studio: è fatto leggendo il codice su Windows. Nulla è stato compilato né provato su
macOS; i punti da provare sono raccolti in [Da verificare su un Mac](#da-verificare-su-un-mac).

## Punto di partenza

- [ARCHITETTURA.md](../ARCHITETTURA.md) ha già il «Contratto per un nuovo sistema operativo»;
  [platform/mod.rs](../../src/boundary/platform/mod.rs) riesporta `win32` sotto `#[cfg(windows)]` e
  si ferma con `compile_error!` sugli altri sistemi.
- `scripts/check-layers.ps1` con [layers.json](../../scripts/layers.json) vieta `windows::`,
  `webview2_com`, `std::os::windows` e `platform::win32` fuori da `boundary/platform`.
- In [Cargo.toml](../../Cargo.toml) `windows` e `webview2-com` sono già dipendenze
  `cfg(windows)`; [build.rs](../../build.rs) salta le risorse Win32 sugli altri sistemi.
- Le dipendenze portabili sono la maggioranza: `libghostty-vt` (Ghostty nasce su macOS), `merman`
  e `resvg`, `spellbook`, `encoding_rs`, `rusqlite` con SQLite incluso, `oracledb`, le crate di
  crittografia. `odbc-api` richiede attenzione (vedi [SQL e ODBC](#sql-e-odbc)).

Misure prese dal codice (indicative, da `grep`):

| Cosa | Quanto |
|---|---|
| Adattatore `win32` | 11.900 righe in 25 file |
| File più grandi dell'adattatore | `browser/mod.rs` 3.007, `render.rs` 1.637, `window.rs` 1.045, `sandbox/mod.rs` 775, `pdf.rs` 679 |
| `APPDATA`, `LOCALAPPDATA`, `USERPROFILE` fuori da `platform` | circa 100 occorrenze in 44 file |
| Nomi di shell e di eseguibili Windows (`powershell`, `wsl`, `cmd.exe`) fuori da `platform` | circa 300 occorrenze in 55 file, molte in commenti e test |
| Chiamate a `Draw::glyph` (icone di Segoe Fluent Icons) fuori da `platform` | 36 |
| `#[cfg(windows)]` fuori da `platform` | 10, quasi tutti test di `sql.rs` |

## Scelte di fondo

### API native di Apple, non un layer portabile

Proposta: AppKit, Core Graphics, Core Text e WebKit tramite le crate `objc2` (`objc2`,
`objc2-foundation`, `objc2-app-kit`, `objc2-web-kit` e le crate dei framework Core). È la stessa
scelta fatta su Windows con Win32 e Direct2D: librerie già caricate dal sistema, nessun ciclo di
disegno continuo, poca RAM.

| Strada | A favore | Contro |
|---|---|---|
| AppKit + Core Graphics/Core Text (proposta) | Stesso modello di oggi (disegno solo su richiesta), font, IME e HiDPI del sistema, binario piccolo | Un futuro port Linux richiede un terzo adattatore |
| winit + wgpu + glyphon | Un adattatore per macOS e Linux | Più RAM, pipeline di testo da rifare, barra del titolo e IME meno controllabili; già scartata per Windows |
| wry/tao per finestra e browser | Browser pronto | Porta un layer di finestre in più e non risolve il disegno |

### Cosa non si porta

Sono feature senza senso su macOS; vanno nascoste, non emulate:

- distribuzioni WSL (`os::wsl_distros`) e lettere di unità di rete (`os::network_drive`);
- PowerShell di Windows, `cmd` e Git Bash come programmi predefiniti;
- import delle connessioni da WinSCP e MobaXterm ([conn_registry.rs](../../src/boundary/platform/win32/conn_registry.rs));
- vecchi suoni con alias di Windows (`Notification.Default` e simili in `sound.rs`);
- avviso «eseguibile aperto» su `cargo build` nell'hook: su macOS un eseguibile in uso si può
  sostituire.

### Tabella delle capacità

Per nascondere queste voci senza spargere `#[cfg]` nell'interfaccia: una funzione in `platform`
che descrive cosa offre il sistema, letta da menu, impostazioni e launcher.

```rust
// boundary/platform/<sistema>/caps.rs
pub struct Caps {
    pub wsl: bool,
    pub sandbox: bool,          // Linux sandbox (richiede JSPI nel webview)
    pub browser_automation: BrowserAutomation, // Full (CDP) | Script (JS iniettato)
    pub conn_import_registry: bool,
    pub exe_lock_warning: bool,
    pub window_border_color: bool,
}
pub fn caps() -> &'static Caps;
```

## Crepe nel contratto di oggi

Sono i punti in cui l'API «neutra» di `platform` porta ancora la forma di Windows. Vanno chiusi
prima di scrivere il secondo adattatore, altrimenti il port costringe a toccare `control` e `ui`.

| Dove | Problema | Proposta |
|---|---|---|
| `Renderer::new`, `set_dpi`, `set_font_size`, `set_font_family`, `frame` | restituiscono `windows::core::Result` | `Result<_, String>` o un errore di `platform` |
| `Window::drag_files` | restituisce `windows::core::Result<()>`, usato in `control/app/drop_glue.rs` | come sopra |
| `Renderer::mono_format_pt`, `window::CLASS_NAME` | pubblici con tipi DirectWrite/Win32, non usati fuori dall'adattatore | `pub(super)` |
| `Window::id() -> isize`, `SPRITZER_HWND`, `os::send_to_window(window: isize)`, `os::find_app_window`, `browser::set_host(hwnd)` | l'handle della finestra fa da indirizzo dell'app | tipo opaco `AppAddress` (stringa): HWND su Windows, percorso di un socket Unix su macOS; variabile rinominata `SPRITZER_APP`, con `SPRITZER_HWND` letta ancora per compatibilità |
| `pty::Spawn::command_line` | una sola stringa, com'è `CreateProcessW` | il contratto resta una stringa; l'adattatore macOS la esegue con la shell di login (vedi [pty e child](#pty-e-child)) |
| `os::raw_arg`, `os::no_console`, `os::new_console`, `os::detached` | concetti di Windows | su macOS non fanno nulla; documentarlo nel contratto |
| `os::set_file_io_priority(&File, …)` | priorità per file | macOS ha solo la priorità di I/O per thread (`setiopolicy_np`): il contratto diventa «priorità di I/O del lavoro di indicizzazione» |
| `os::is_file_locked`, `os::open_exclusive` | su Windows i lock sono obbligatori | su macOS sono solo consultivi (`flock`): dichiararlo, e spegnere `exe_lock_warning` |
| `Event::Wheel { delta }` in unità di 120 | scatti della rotella | il trackpad dà pixel: l'adattatore converte; in seguito un evento di scorrimento fine |
| `Event::MoveStart/Moving/MoveEnd { canceled }` | ciclo modale di Win32, con Esc che annulla | su macOS il trascinamento lo fa il window server: `Moving` da `windowDidMove`, `canceled` sempre `false` |
| `Draw::glyph(code: char, …)` | codici di Segoe Fluent Icons | enum neutro di icone (vedi [Icone e font](#icone-e-font)) |
| `entity::keys` | numerazione dei virtual-key di Windows | resta così (è il formato di `config.toml`, già documentato): l'adattatore traduce i `kVK_*` |

Due usi di API di sistema sfuggono a `check-layers` perché non passano dal crate `windows`:

- `GetShortPathNameW` dichiarata con `#[link(name = "kernel32")]` in
  [statusline.rs](../../src/boundary/cli/statusline.rs) (`exe_command`);
- `QueryPerformanceFrequency` in [pane.rs](../../src/entity/term/pane.rs), già con il ramo
  `#[cfg(not(windows))]`.

Proposta: spostare la prima in `platform::os` e aggiungere `link\(name` ai pattern vietati di
`layers.json`.

## Lavoro fuori dall'adattatore

### Cartelle

Oggi ogni modulo legge da sé `APPDATA`, `LOCALAPPDATA` o `USERPROFILE` (`persist`, `chat_store`,
`chat_drafts`, `chat_models`, `index/store`, `prompt_quota`, `mcp`, `statusline`, `programs`,
`project_agents`, gli adattatori degli agenti…). Proposta: un solo modulo `platform::dirs`.

| Funzione | Windows | macOS |
|---|---|---|
| `config()` | `%APPDATA%\spritzer` | `~/Library/Application Support/spritzer` |
| `data()` | `%LOCALAPPDATA%\spritzer` | `~/Library/Application Support/spritzer` |
| `cache()` (indici, catture) | `%LOCALAPPDATA%\spritzer` | `~/Library/Caches/spritzer` |
| `home()` | `%USERPROFILE%` | `$HOME` |

Le cartelle degli agenti (`~/.claude`, `~/.codex`, `~/.copilot`) dipendono solo da `home()`.
`control::workspace::home()` oggi ripiega su `C:\`: va spostata su `dirs::home()`.

### Percorsi

Molti punti di `entity` e `control` trattano `\` e `/` insieme (per esempio
`workspace::basename`), e questo su macOS funziona. Da controllare uno per uno i punti che
assumono una lettera di unità, che convertono `/` in `\` o che confrontano i percorsi senza
distinguere maiuscole: `entity/drop_paths.rs`, `entity/cli_launch.rs`, `entity/file_ops.rs`, la
lettura dei transcript in `session_files`, `statusline::exe_command`. Il file system predefinito
di macOS non distingue le maiuscole ma le conserva, come NTFS.

### Shell e programmi

[programs.rs](../../src/boundary/system/programs.rs) rileva PowerShell, Git Bash, WSL e gli
agenti, e costruisce le righe di comando con le regole di quoting di Windows.

- Programmi predefiniti su macOS: la shell dell'utente (`$SHELL`, di norma zsh), bash, e `pwsh`
  solo se installato.
- Integrazione della shell (cartella corrente e fine comando con OSC): oggi esiste lo script per
  PowerShell e quello per bash; serve quello per zsh (`precmd`/`preexec`).
- `quote_arg`, `resolve_program` (ricerca nel PATH con `PATHEXT`), `agent_command`: una variante
  POSIX.
- **PATH delle app avviate dal Finder.** Un'app aperta dal Finder o dal Dock non eredita il PATH
  della shell: `claude`, `codex`, `git` installati con Homebrew o npm non si troverebbero.
  All'avvio l'adattatore deve leggere l'ambiente della shell di login (`$SHELL -l -c env`, con un
  limite di tempo) e usarlo per la rilevazione e per i processi figli.

### Tastiera e scorciatoie

- `Mods` ha già `meta` («Tasto Windows / Command») e `Chord` ha `win`. Manca il concetto di
  modificatore dell'app: in `control` i controlli sono scritti come `mods.ctrl` (oltre 150
  occorrenze di «ctrl» in più di 30 file).
- Proposta: `Mods::primary()` (Ctrl su Windows, Cmd su macOS) per le scorciatoie dell'app
  (copia, incolla, nuova tab, cerca), lasciando `ctrl` dove significa davvero Ctrl (Ctrl+C al
  terminale, Ctrl+clic). Nel keymap un token `cmd`, e una tabella di predefiniti per sistema.
  Senza questo, su macOS Ctrl+C non può essere insieme «copia» e «interrompi».
- Option: per le tastiere italiane serve a scrivere `@`, `#`, `[`, `{`. Impostazione «Option come
  Alt» spenta in partenza, come nei terminali per macOS.
- Tasti morti e composizione arrivano dal protocollo `NSTextInputClient`, da mappare su
  `ImeStart`/`ImeComposition`/`ImeEnd`/`Char`.

### Icone e font

- `Draw::glyph` riceve un punto di codice di Segoe Fluent Icons, che su macOS non esiste.
  Proposta: un enum `Glyph` in `entity` con i nomi delle icone usate; su Windows resta il font di
  sistema, su macOS la mappa va su SF Symbols (`NSImage` con `systemSymbolName`), che Apple
  concede di usare nelle app per i propri sistemi. Alternativa: disegnarle come vettori, come già
  fa [icons.rs](../../src/boundary/ui/icons.rs) per i programmi.
- Font dell'interfaccia: Segoe UI 9 pt diventa il font di sistema (`NSFont.systemFont`); font del
  terminale di ripiego: Menlo al posto di Consolas. Le metriche cambiano: le misure fisse
  dell'interfaccia (altezze di riga, larghezze delle tab in `entity/titlebar.rs`) vanno
  riguardate a schermo.

### Hook, statusline, MCP

- I comandi scritti in `~/.claude/settings.json` hanno la forma `<percorso>/spritzer.exe hook`
  ([hook.rs](../../src/boundary/cli/hook.rs), `statusline::exe_command`). Su macOS:
  `/Applications/Spritzer.app/Contents/MacOS/spritzer hook`, con le virgolette POSIX.
- `is_hook_command` e i test riconoscono `spritzer.exe`: accettare anche `spritzer`.
- L'analisi dei comandi `cargo build` nell'hook tratta `Bash` e `PowerShell`: resta valida, ma
  l'avviso sull'eseguibile aperto si spegne con `caps().exe_lock_warning`.
- Canale hook → app: oggi `WM_COPYDATA`; su macOS un socket Unix in `dirs::data()`, lo stesso
  usato per l'istanza unica e per `launch` (`os::find_app_window`, `os::send_launch`).
- [mcp.rs](../../src/boundary/cli/mcp.rs) usa già TCP su 127.0.0.1 con porta e token in un file:
  cambia solo la cartella.

### Menu e abitudini di macOS

- Barra dei menu di sistema con almeno: menu dell'app (Informazioni, Impostazioni Cmd+,, Nascondi,
  Esci Cmd+Q), Modifica (Annulla, Taglia, Copia, Incolla, Seleziona tutto), Finestra, Aiuto.
  Senza menu Modifica alcune scorciatoie standard non arrivano ai campi di testo dei pannelli di
  sistema.
- Chiudere l'ultima finestra: decidere se l'app esce (come oggi) o resta nel Dock.
- Schermo intero nativo e Spaces: da provare con le finestre secondarie e con il docking dei pane.

### Testi e documentazione

- `entity/i18n.rs` cita «Gestione credenziali», PowerShell, WSL: varianti per macOS («Portachiavi»).
- `docs/kb/`, sito e schermate (`scripts/screenshots.ps1`) descrivono Windows: una guida di
  installazione per macOS e le differenze per area.
- I test con `#[cfg(windows)]` di `sql.rs` (driver «SQL Server» di sistema) restano di Windows.

## Mappa dei moduli

Dimensione: P piccolo (fino a 200 righe), M medio (200-600), G grande (oltre 600), sulla base del
file corrispondente in `win32`.

| Modulo | Windows oggi | macOS | Dim. | Note |
|---|---|---|---|---|
| `window` | Win32, messaggi, barra del titolo propria | `NSApplication`, `NSWindow`, `NSView` | G | vedi sotto |
| `gfx` | Direct2D + DirectWrite, WIC per le immagini | Core Graphics + Core Text, ImageIO | G | vedi sotto |
| `pty` | ConPTY + Job Object | `openpty` + `posix_spawn`, sessione e gruppo di processi | M | vedi sotto |
| `child` | pipe + Job Object | `std::process` con gruppo di processi proprio | P | `kill_tree` = segnale al gruppo |
| `clipboard` | `CF_UNICODETEXT`, `CF_HDROP`, immagini | `NSPasteboard` | M | non esiste «taglia file»: `set_files(cut: true)` si tratta come copia più spostamento all'incolla |
| `http` | WinHTTP | `NSURLSession` | M | usa proxy e certificati del sistema, come WinHTTP; alternativa `ureq` |
| `watch` | `ReadDirectoryChangesW` | FSEvents con eventi per file | P | FSEvents raggruppa e ritarda: il callback accetta già `None` = «rileggi tutto» |
| `pdf` | `Windows.Data.Pdf` | `CGPDFDocument` (o PDFKit) | M | disegno diretto in un `CGBitmapContext` BGRA premoltiplicato: coincide con `Raster` |
| `secrets` | Gestione credenziali | Portachiavi (`SecItem*`, password generica) | P | vedi firma del codice |
| `dpapi` | DPAPI | chiave AES casuale nel Portachiavi + `aes-gcm` (già fra le dipendenze) | P | i valori cifrati non passano da una macchina all'altra, come oggi |
| `sound` | `PlaySoundW` + sintesi propria | `NSSound` o AudioToolbox dai campioni | P | `sound/synth.rs` è calcolo puro: si può spostare in `entity` e condividere |
| `capture` | scrittura atomica del PNG | uguale | P | nessuna API di sistema: il file si condivide |
| `os` | ToolHelp, registro, `WM_COPYDATA`, priorità | `libproc`, `sysctl`, socket Unix, QoS | M | vedi sotto |
| `conn_registry` | registro (WinSCP, MobaXterm) | risultati vuoti | P | voce nascosta da `caps()` |
| `browser` | WebView2 + barra in GDI | `WKWebView` + barra ridisegnata | G | vedi sotto |
| `sandbox` | WebView2 nascosto | `WKWebView` nascosto, se c'è JSPI | G | vedi sotto |
| dialoghi (`confirm`, `prompt`) | finestre Win32 a tema | `NSPanel` propri o `NSAlert` | M | i colori del tema oggi sono passati (`PromptColors`) |

### window

- Finestra principale con `fullSizeContentView`, titolo nascosto e barra trasparente: il
  contenuto arriva fino in alto come oggi. I tre controlli (chiudi, riduci, ingrandisci) li
  disegna il sistema **a sinistra**: `entity::titlebar` deve lasciare lo spazio e non disegnare i
  propri; `caption_state` perde hover e pressione dei controlli.
- Trascinamento dalle zone di `TitleZones`: `performWindowDragWithEvent:`; doppio clic secondo la
  preferenza di sistema (ingrandisci o riduci).
- Disegno su richiesta: `invalidate` = `setNeedsDisplay`, `Event::Paint` da `drawRect:`.
- Risveglio dai thread (`Waker`): blocco sulla coda principale o sorgente del run loop.
- HiDPI: `dpi = 96 × backingScaleFactor`; `Event::DpiChanged` quando la finestra cambia schermo.
- Corrispondenze dirette: `set_opacity` → `alphaValue`; `flash_if_background` →
  `requestUserAttention` (icona che rimbalza nel Dock); `set_dark_title_bar` → `NSAppearance`;
  `set_border_color` non fa nulla; `pick_folder`/`pick_file`/`save_file` → `NSOpenPanel` e
  `NSSavePanel`; `drag_files` e `Event::DropFiles` → `NSDraggingSource`/`NSDraggingDestination`;
  `caret_blink_ms`, `double_click`, `animations_enabled` → preferenze di sistema
  (`NSEvent.doubleClickInterval`, «Riduci movimento»).
- Docking dei pane fra finestre (`begin_move_drag`, `move_client_to`, `Moving`): è la parte più
  legata al ciclo modale di Win32 e va riprovata per intero.

### gfx

- `Renderer`/`Draw` su un `CGContext` della vista; testo con Core Text (`CTLine`, `CTFrame` per
  `TextLayout`, `CTFontDrawGlyphs` per le celle del terminale).
- Coordinate: Core Graphics ha l'origine in basso; la vista si dichiara `isFlipped` e il testo
  va disegnato con la matrice corretta.
- `decode_image` (oggi WIC): ImageIO (`CGImageSource`), stessi formati.
- Prestazioni: Direct2D disegna con la scheda grafica, Core Graphics sulla CPU. Per il terminale
  serve una cache dei glifi e il ridisegno delle sole righe cambiate; se non basta, il passo
  successivo è un livello Metal solo per la griglia. È il rischio tecnico principale del port.
- `monospace_fonts`: `NSFontManager` filtrato sui font a larghezza fissa.

### pty e child

- `openpty`, poi `posix_spawn` (o `fork` + `login_tty`) con nuova sessione, terminale di
  controllo e `TERM=xterm-256color` (ConPTY non lo richiede, una PTY Unix sì).
- `resize` = `ioctl(TIOCSWINSZ)`; la lettura resta un thread per pane come oggi.
- La riga di comando si esegue come `$SHELL -l -c 'exec <riga>'`: così valgono il PATH e gli
  alias dell'utente, e non serve riscrivere il quoting.
- **Chiusura dei figli.** Il Job Object con `KILL_ON_JOB_CLOSE` non ha un equivalente. Per le PTY
  ci pensa il kernel: chiuso il lato master (anche per un crash dell'app) la sessione riceve
  `SIGHUP`. Per i processi su pipe (`child`, cioè gli agenti delle conversazioni) resta solo la
  chiusura di stdin, che non tutti i programmi rispettano. Rinforzo proposto: un sottocomando
  guardiano (`spritzer reap <pid-app>`) che aspetta la fine dell'app con `kqueue`
  (`EVFILT_PROC`, `NOTE_EXIT`) e manda il segnale ai gruppi di processi registrati.
- `Job::terminate` e `Proc::kill_tree`: `kill(-pgid, SIGTERM)`, poi `SIGKILL` dopo un'attesa.

### os

| Funzione | macOS |
|---|---|
| `running_pids`, `process_tree`, `process_trees_info` | `proc_listpids`, `proc_pidinfo` (libproc) |
| `process_command_line` | `sysctl` `KERN_PROCARGS2` |
| `local_offset` | `localtime_r` |
| `set_low_priority` | classe QoS del thread (`UTILITY`/`BACKGROUND`), che rallenta anche l'I/O |
| `set_file_io_priority` | `setiopolicy_np` sul thread di indicizzazione |
| `private_bytes` | `task_info`, `phys_footprint` |
| `fatal_message`, `info_message` | `NSAlert` |
| `print_console` | scrittura su stdout: non serve agganciare una console |
| `find_app_window`, `send_to_window`, `send_launch` | socket Unix in `dirs::data()` |
| `wsl_distros`, `network_drive` | vuoto, `false` |

### browser

- Pannello: `WKWebView` come vista figlia; `set_bounds` e `set_cutouts` diventano geometria e
  maschere della vista. La barra, oggi disegnata in GDI dentro l'adattatore con Segoe UI e
  Segoe Fluent Icons, va rifatta: conviene disegnarla con `Draw` come il resto dell'interfaccia,
  così non si duplica per sistema.
- Automazione. Oggi passa dal protocollo DevTools di WebView2. `WKWebView` non espone un
  protocollo equivalente: `isInspectable` apre solo il Web Inspector di Safari, a mano. Metodi
  usati e sostituti:

| Oggi (DevTools) | macOS | Limite |
|---|---|---|
| `Runtime.evaluate` | `evaluateJavaScript` / `callAsyncJavaScript` | nessuno di rilievo |
| `Page.captureScreenshot` | `takeSnapshot` | solo l'area visibile, salvo ridimensionare la vista |
| `Runtime.consoleAPICalled`, `Runtime.exceptionThrown`, `Log.enable` | script iniettato a inizio documento che inoltra `console.*` e `window.onerror` con `WKScriptMessageHandler` | mancano gli avvisi generati dal motore |
| `Network.responseReceived`, `Network.loadingFailed` | lo stesso script avvolge `fetch` e `XMLHttpRequest`; `WKNavigationDelegate` per i documenti | non si vedono immagini, CSS e script falliti |
| `Input.dispatchMouseEvent`, `Input.dispatchKeyEvent`, `Input.insertText` | eventi creati da JavaScript, oppure `NSEvent` sintetici inviati alla vista | gli eventi JavaScript non sono «fidati»: alcuni controlli non reagiscono; da provare la via `NSEvent` |

  Gli strumenti MCP `browser_*` restano gli stessi, con `caps().browser_automation = Script` per
  dichiarare i limiti nella descrizione del server.

### sandbox

La Linux sandbox gira in una pagina che richiede JSPI. Secondo caniuse JSPI è presente da
Safari 27; la richiesta a WebKit era ancora aperta nel 2024 e non ho trovato le note di rilascio
di WebKit che lo confermano. `WKWebView` usa il WebKit del sistema: la feature dipenderebbe dalla
versione di macOS. Proposta: `caps().sandbox` calcolato a runtime con la stessa prova che la
pagina fa già (`checkJspi()`), e voce nascosta se manca. Da provare anche l'isolamento
cross-origin (COOP/COEP) servendo la pagina con un `WKURLSchemeHandler`.

### SQL e ODBC

- SQLite (`rusqlite` con libreria inclusa) e Oracle (`oracledb`, Rust puro) non richiedono nulla.
- `odbc-api` su macOS si collega a unixODBC. Collegato in modo dinamico, l'app non partirebbe
  su un Mac senza `libodbc`. Due strade:
  1. feature `vendored-unix-odbc` di `odbc-sys` (compila unixODBC e lo collega staticamente):
     nessuna installazione, ma unixODBC è LGPL e va valutato come le altre dipendenze con
     obblighi (`scripts/fetch-gpl-sources.ps1`);
  2. ODBC dietro una feature Cargo, spenta nella build macOS: restano SQLite e Oracle.
- I driver ODBC su macOS li installa l'utente (Homebrew) e si registrano in `odbcinst.ini`: la
  guida delle connessioni va riscritta per questo.
- «Apri nel terminale» usa la CLI del motore: stesso comportamento, percorsi diversi.

### SSH e Git

- `/usr/bin/ssh` è già nel sistema; `SSH_ASKPASS` con `SSH_ASKPASS_REQUIRE=force` funziona con
  OpenSSH recente ([ssh_askpass.rs](../../src/boundary/cli/ssh_askpass.rs) cambia solo il nome
  dell'eseguibile).
- `git`: su un Mac senza gli strumenti da riga di comando di Xcode `/usr/bin/git` apre la
  richiesta di installazione. La rilevazione deve riconoscere il caso e non richiamarlo ogni 3 s.

## Distribuzione

- **Pacchetto.** `Spritzer.app` con `Info.plist`, icona `.icns` (da `assets/spritzer-256.png`
  serve una sorgente più grande), eseguibile universale (`aarch64-apple-darwin` +
  `x86_64-apple-darwin` uniti con `lipo`). `spritzer-sql` dentro `Contents/MacOS`.
- **Firma e notarizzazione.** Senza, Gatekeeper blocca l'app scaricata. Servono l'iscrizione
  all'Apple Developer Program (a pagamento, annuale), un certificato «Developer ID Application»,
  firma con runtime protetto (`codesign --options runtime --timestamp`), invio con
  `xcrun notarytool submit --wait` e `stapler staple`. Ogni eseguibile nel pacchetto va firmato.
- **Niente Mac App Store.** L'App Sandbox vieta di avviare programmi arbitrari, che è il
  mestiere di Spritzer.
- **Permessi (TCC).** I processi nei terminali ereditano l'identità dell'app: al primo accesso a
  Documenti, Scrivania, Download o a dischi esterni macOS chiede il permesso a nome di Spritzer.
  Vanno messe in `Info.plist` le descrizioni d'uso, e nella guida la voce «Accesso completo al
  disco».
- **Portachiavi e firma.** Il Portachiavi lega l'accesso alla firma dell'app: le build di
  sviluppo non firmate chiedono la password a ogni ricompilazione. In sviluppo conviene una firma
  locale stabile.
- **Installazione.** `install.ps1` diventa un `install.sh` (`curl … | sh`, copia in
  `/Applications` o `~/Applications`) e, in seguito, un cask Homebrew. Il percorso
  dell'eseguibile nel pacchetto è stabile: va bene per i comandi di hook, statusline e MCP.
- **Aggiornamento.** [update.rs](../../src/boundary/system/update.rs) oggi apre PowerShell con
  `install.ps1`. Su macOS: stesso controllo su `SHA256SUMS.txt`, poi uno script che aspetta
  l'uscita dell'app, sostituisce il pacchetto e la riapre.
- **CI.** Un job `macos` in [release.yml](../../.github/workflows/release.yml) accanto a
  `windows-x64`, con Zig 0.15.2, i due target Rust, `cargo test`, il controllo dei livelli
  (`pwsh` c'è sui runner macOS), firma e notarizzazione con i segreti del repository.
- **Sviluppo.** `dev.ps1`, `build-base.ps1` e gli script dei worktree sono PowerShell: girano
  con `pwsh` anche su macOS, ma i percorsi (`C:\dev\target`) vanno resi configurabili.

## Piano di lavoro

### Fase 0: preparazione su Windows, senza Mac

Ogni passo è una modifica che non cambia nulla per chi usa Windows e si verifica con i test
esistenti e con `check-layers`.

1. `platform::dirs` e sostituzione di tutte le letture di `APPDATA`/`LOCALAPPDATA`/`USERPROFILE`.
2. Errori neutri in `gfx` e `window`; `mono_format_pt` e `CLASS_NAME` non più pubblici.
3. `AppAddress` al posto dell'handle: variabile `SPRITZER_APP`, `os::send_to_app`.
4. `platform::caps()` e voci dell'interfaccia che la leggono (WSL, sandbox, import dal registro).
5. `Mods::primary()`, token `cmd` nel keymap, predefiniti per sistema.
6. Enum `Glyph` al posto dei punti di codice in `Draw::glyph`.
7. `GetShortPathNameW` dentro `platform::os`; regola `link\(name` in `layers.json`.
8. Programmi predefiniti, quoting e integrazione della shell divisi per sistema in `programs.rs`.
9. Barra del browser disegnata con `Draw` (toglie circa un terzo di `browser/mod.rs`
   dall'adattatore).
10. `sound/synth.rs` in `entity`.

Criterio di uscita: `cargo check --target aarch64-apple-darwin` arriva al solo `compile_error!`
di `platform/mod.rs` (richiede Zig per libghostty e nessuna crate di Windows nel grafo: da
provare, vedi sotto).

### Fase 1: adattatore minimo

`window`, `gfx`, `pty`, `child`, `clipboard` (solo testo), `os`, `dirs`, dialoghi; gli altri
moduli come segnaposto con la capacità spenta. Obiettivo: terminali, layout, impostazioni e
conversazioni con gli agenti funzionanti su un Mac.

Criterio di uscita: una giornata di lavoro reale dentro Spritzer su macOS con Claude Code in un
terminale e in una conversazione, senza blocchi; CPU vicina a zero a riposo.

### Fase 2: moduli indipendenti

Si possono fare in parallelo, uno per agente, perché toccano file diversi: `http` (API explorer,
aggiornamenti), `secrets` e `dpapi` (password SQL e SSH), `watch` (explorer e indice), `pdf`,
`sound`, appunti con file e immagini, trascinamento dei file.

### Fase 3: browser e sandbox

`WKWebView`, automazione via script con i limiti dichiarati, poi la sandbox se JSPI c'è.

### Fase 4: distribuzione

Pacchetto, firma, notarizzazione, job di rilascio, `install.sh`, aggiornamento, guida e schermate
per macOS nel sito.

## Rischi

| Rischio | Effetto | Contromisura |
|---|---|---|
| Core Graphics lento sulla griglia del terminale | scorrimento a scatti con finestre grandi | cache dei glifi, ridisegno parziale; livello Metal solo per la griglia |
| Automazione del browser più povera | gli agenti vedono meno errori di rete e alcuni clic non funzionano | limiti dichiarati in `caps()`; provare gli `NSEvent` sintetici |
| JSPI assente sul macOS dell'utente | niente Linux sandbox | capacità calcolata a runtime |
| Processi orfani dopo un crash | agenti che restano in esecuzione | sottocomando guardiano |
| PATH povero dal Finder | agenti «non installati» | ambiente letto dalla shell di login |
| Due adattatori da tenere allineati | ogni feature che tocca `platform` costa doppio | regola nelle skill delle feature: l'API di `platform` cambia insieme nei due adattatori, il job macOS in CI lo verifica |
| Costo e tempi della firma Apple | rilasci più lenti | notarizzazione nel job di rilascio, non a mano |

## Da verificare su un Mac

1. `libghostty-vt` 0.2 con Zig 0.15.2 compila per `aarch64-apple-darwin` e `x86_64-apple-darwin`.
2. `merman`, `resvg`, `rusqlite`, `oracledb` compilano e passano i test.
3. `odbc-sys` con `vendored-unix-odbc`: build, dimensione, licenza.
4. JSPI in `WKWebView` sulla versione corrente di macOS e isolamento cross-origin con uno schema
   proprio.
5. Velocità di Core Text + Core Graphics su una griglia 200×60 che scorre.
6. Eventi di tastiera e mouse sintetici verso `WKWebView`.
7. `SIGHUP` ai figli della PTY dopo `kill -9` dell'app; comportamento degli agenti su pipe.
8. Richieste di permesso (TCC) al primo `ls ~/Documents` in un terminale.
9. Barra del titolo: zone di trascinamento accanto ai tre controlli, schermo intero, docking dei
   pane fra finestre.

## Fonti

- Codice del progetto: [ARCHITETTURA.md](../ARCHITETTURA.md),
  [platform/mod.rs](../../src/boundary/platform/mod.rs),
  [win32/](../../src/boundary/platform/win32/mod.rs), [input.rs](../../src/control/input.rs),
  [keys.rs](../../src/entity/keys.rs), [keymap.rs](../../src/entity/keymap.rs),
  [titlebar.rs](../../src/entity/titlebar.rs),
  [programs.rs](../../src/boundary/system/programs.rs),
  [hook.rs](../../src/boundary/cli/hook.rs), [statusline.rs](../../src/boundary/cli/statusline.rs),
  [mcp.rs](../../src/boundary/cli/mcp.rs), [update.rs](../../src/boundary/system/update.rs),
  [Cargo.toml](../../Cargo.toml), [layers.json](../../scripts/layers.json),
  [release.yml](../../.github/workflows/release.yml); `build.rs` di `odbc-sys` 0.31.3 (feature
  `static`, `vendored-unix-odbc`, ricerca delle librerie di Homebrew).
- [STUDIO-SANDBOX-UNKERNEL.md](STUDIO-SANDBOX-UNKERNEL.md) — requisito JSPI della sandbox.
- [objc2 (docs.rs)](https://docs.rs/objc2/) — crate di base e crate dei framework Apple
  (`objc2-foundation`, `objc2-app-kit`, `objc2-web-kit`…), generate dagli SDK di Xcode.
- [Enabling the Inspection of Web Content in Apps (WebKit)](https://webkit.org/blog/13936) e
  [WKWebView.isInspectable (Apple)](https://developer.apple.com/documentation/webkit/wkwebview/isinspectable)
  — l'ispezione di un `WKWebView` passa dal Web Inspector di Safari; nessun protocollo pubblico
  per comandarla dall'app.
- [JavaScript promise integration (caniuse)](https://caniuse.com/wf-wasm-jspi) e
  [WebKit bug 283054](https://bugs.webkit.org/show_bug.cgi?id=283054) — stato di JSPI nei motori;
  Safari 27 secondo caniuse, da confermare.
- [Signing your apps for Gatekeeper (Apple)](https://developer.apple.com/developer-id) — Developer
  ID e notarizzazione per le app distribuite fuori dal Mac App Store.
- [Automatic code signing and notarization for macOS apps using GitHub Actions](https://dev.to/federicoterzi/automatic-code-signing-and-notarization-for-macos-apps-using-github-actions-1ne8)
  — certificato in un portachiavi temporaneo del runner e credenziali di `notarytool` nei segreti.
