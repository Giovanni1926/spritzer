# Architettura: Entity-Boundary-Control

Il codice è diviso in tre livelli, uno per cartella di `src/`. Lo scopo è poter cambiare
interfaccia grafica e sistema operativo (macOS, Linux) e architettura (ARM64) toccando solo gli
adattatori, senza riscrivere dominio e casi d'uso.

```text
src/
├── entity/      dominio, indipendente dalla piattaforma
├── control/     casi d'uso: App, input, PTY, workspace
└── boundary/    tutto ciò che sta al confine con l'esterno
    ├── ui/          widget disegnati dall'app (portabili)
    ├── system/      sistemi esterni: git, consumo agenti, disco, programmi installati, ODBC
    ├── cli/         sottocomandi usati da altri programmi: statusline, hook, mcp
    └── platform/    adattatori del sistema operativo
        ├── mod.rs       facciata neutra: gfx, window, pty, clipboard, browser, sandbox, sound, os, secrets
        └── win32/       implementazione Windows (Win32, Direct2D, ConPTY, WebView2)
```

## I livelli

**Entity** (`src/entity`): dati e regole che non dipendono da come vengono mostrati né da dove
girano.

| Modulo | Contenuto |
|---|---|
| `geom` | `Rect` e `Color` in DIP, `hex`/`rgb` |
| `chrome` | geometria fissa della cornice: «×» delle tab, «✕» del pannello impostazioni |
| `layout` | albero degli split stile tmux; asse e spazio per dividere un pane |
| `theme`, `config`, `keymap`, `keys` | temi e colore dello stato di un agente, `config.toml`, scorciatoie, codici dei tasti e loro codifica per il terminale (tasti speciali, Ctrl+S/Ctrl+X in win32-input-mode) |
| `term` | stato VT di un pane (libghostty-vt, portabile), scanner OSC, copy mode, riconoscimento dell'attesa input, messaggio di avvio non riuscito |
| `text` | buffer dell'editor, evidenziazione sintattica, parser Markdown |
| `file_tree` | albero dei file dell'explorer |
| `ssh` | connessioni SSH salvate e gruppi, argomenti di `ssh` e `scp`, lettura di `~/.ssh/config` |
| `update` | confronto delle versioni e lettura di `SHA256SUMS.txt` per l'avviso di aggiornamento |
| `upload` | testo dei file trascinati sui terminali locali e coda degli invii SSH |
| `sql` | connessioni SQL salvate (mai password), profili dei driver, stringa di connessione ODBC, divisione delle istruzioni, istruzioni che modificano, modello dei risultati, TSV |
| `sql_script` | script eseguito fuori dall'app: istruzioni con la posizione nel testo, istruzioni che modificano (più prudente della conferma dell'app), posizione di un errore nello script |
| `sql_view` | vista dei risultati SQL: ordinamento e filtro come permutazione delle righe caricate, statistiche della selezione, esportazioni (TSV, CSV, Markdown, JSON, `INSERT`), tabella di testo, formattazione del visualizzatore di valore, posizione degli errori del driver nell'istruzione |
| `http_file` | file `.http`/`.rest` dell'API explorer: lettura e scrittura canonica, query, autenticazione, variabili e ambienti, formattazione JSON/XML |
| `soap` | SOAP 1.1/1.2 dagli header, busta di un'operazione, lettura del WSDL (roxmltree) |

**Control** (`src/control`): i casi d'uso.

| Modulo | Contenuto |
|---|---|
| `input` | `Event` (tasti, mouse, timer, IME, risvegli), `Reply`, `Handler`, `Waker`, `Mods` |
| `app` | `App`: riceve gli `Event`, decide usando le entity, chiede ai boundary di mostrare |
| `pty` | coda `Inbox` fra i thread dei processi e il thread UI |
| `workspace` | workspace, programmi da avviare, colonne laterali (WORKSPACE e albero a sinistra; AGENTI a destra) |
| `app/conn_editor` | editor delle connessioni delle schede «SSH» e «SQL»: elenco a sinistra, modulo a destra, tasti, mouse, menu delle scelte |
| `app/ssh_settings` | scheda «SSH» del pannello impostazioni (connessioni per gruppo, host di `~/.ssh/config`) |
| `app/sql_settings` | scheda «SQL» del pannello impostazioni (connessioni per gruppo, driver ODBC, prova, password) |

`App` è un solo tipo, ma i suoi metodi stanno in più file: ogni file figlio di `src/control/app/`
aggiunge un blocco `impl App` (metodi `pub(super)`, visibili a tutto `app`). In `app.rs` restano
la struttura `App`, le costanti comuni, `Handler` (`handle` e lo smistamento `handle_main`, una riga per evento verso un metodo `on_*`) e gli
aiuti di tutti (`invalidate`, `dip`, `client_dip`, `focused`, `eat_char`).

| File in `src/control/app/` | Contenuto |
|---|---|
| `startup` | `run` (finestra e `App` iniziale), `start`, cartella montata e thread per la sandbox |
| `paint` | disegno della finestra, una funzione per zona: colonna di sinistra, barra delle tab, colonna AGENTI, pane, barra di stato, pulsanti in alto, pannelli, popup e menu sopra tutto |
| `keys` | tasti e caratteri: catena di gestori per chi ha il focus, azioni della keymap per gruppo, input e incolla al pane, ricerca nel terminale |
| `mouse` | pressione, rilascio, movimento, click, tasto destro e rotella divisi per zona; cursore; trascinamento dei divisori e del bordo della colonna di sinistra |
| `panes` | `PaneIo`, `PaneState`, avvio, split, chiusura, background e riquadro dei terminali in background, rinomina, output dei processi, stato «attende input» |
| `workspaces` | selettore e riga WORKSPACE, scelta, creazione, cambio e chiusura dei workspace, `restore` e `save` di `layout.json` |
| `geometry` | colonne, area dei pane, pannello del browser, barra delle tab, intestazioni e riquadro, `relayout` |
| `menus` | `MenuCtx`, menu a comparsa e launcher |
| `settings_glue` | pannello impostazioni: apertura, schede, tasti, click (il contenuto delle schede è in `general_settings`, `ssh_settings`, `sql_settings`, `ws_settings`) |
| `*_glue`, altri | una funzione dell'app ciascuno (git, sessioni, indici, ricerca, documenti staccati, upload SSH, tooltip, ...) |

**Boundary** (`src/boundary`): interfaccia utente, sistemi esterni e sistema operativo.
Per l'API explorer: `system/api_client` invia le richieste su un thread (risveglio
`Wake::Api`), `platform::http::send` è la richiesta HTTP generica su WinHTTP, `ui/explorer/api_form`
è la vista «Modulo» dei file `.http` dentro l'editor.
Per l'SQL: `system/sql` esegue le query via ODBC (`odbc-api`, portabile: driver manager di
Windows, unixODBC/iODBC altrove), un thread per connessione aperta, risveglio `Wake::Sql`;
`ui/explorer/sql_panel` è la barra SQL e il pannello «Risultati» sotto l'editor dei `.sql` (con
`sql_viewer`: visualizzatore di valore, vista record, modalità testo); `SQLCancel` da un altro thread
usa `odbc_api::sys` (odbc-sys) sull'handle registrato dal thread della connessione;
Oracle non passa da ODBC: `system/sql_oracle_native` usa il driver in Rust `oracledb` (feature
`oracle`, ogni chiamata dentro `catch_unwind`), testi, celle e query
del catalogo stanno in `entity/sql_oracle`. `system/sql_catalog` legge il catalogo un ramo alla volta
(schemi, tabelle di uno schema, colonne di una tabella), mai tutto insieme;
`platform::secrets` tiene le password.
`system/sql_exec` (modulo `sql::exec`) esegue uno script in modo sincrono fuori dall'app (base di
`spritzer-sql`, CLI e server MCP): stesso corpo del thread di connessione, un `Run` e un `Close`,
eventi raccolti con `take` senza `Waker`; password solo dalla Gestione credenziali.
Gli editor delle connessioni usano due widget generici di `ui`: `ui/form` (modulo a campi con
modifica in linea, validazione, scelte e pulsanti) e `ui/conn_list` (elenco per gruppo con ricerca).

## Regole di dipendenza

1. `entity` non usa `control`, `boundary` né API di sistema.
2. `control` e `boundary` (tranne `boundary/platform/`) non usano API di sistema (`windows::`,
   `std::os::windows`, `webview2_com`) né il modulo `win32`: passano dai moduli neutri
   riesportati da `boundary::platform`.
3. Solo `boundary/platform/<sistema>/` conosce il sistema operativo.

`scripts/check-layers.ps1` verifica le regole 1 e 2 (codice di uscita 1 se una è violata).
Elenca anche, come avviso che non cambia il codice di uscita, i file `.rs` di `src/` oltre 1500
righe (contate fino al blocco `#[cfg(test)]`): sono i candidati da dividere in moduli.

`boundary` e `control` comunicano nei due sensi, come prevede il modello ECB: l'adattatore della
finestra consegna gli eventi a un `control::input::Handler` (l'`App`), e l'`App` usa i servizi
di `boundary` (disegno, finestra, PTY, browser, git).

## Il flusso di un evento

1. `boundary::platform::window::run` crea la finestra e gira il ciclo dei messaggi.
2. Ogni messaggio Win32 diventa un `Event` neutro (`WM_KEYDOWN` → `Event::KeyDown { key, mods }`,
   `WM_LBUTTONDBLCLK` → `Event::MouseDown { double: true, .. }`, `WM_COPYDATA` di un hook →
   `Event::Hook`, ...). Le coordinate sono pixel dell'area client, i tasti sono i codici di
   `entity::keys`.
3. `App::handle` decide e risponde con `Reply::Handled`, `Reply::Default` (comportamento
   predefinito del sistema) o `Reply::Cursor`.
4. I thread di lavoro (PTY, git, consumo, browser) svegliano il thread UI con un `Waker`, che
   arriva come `Event::Wake(Wake::Pty)` e simili.

## Contratto per un nuovo sistema operativo

Un port (macOS, Linux) aggiunge `boundary/platform/<sistema>/` e lo riesporta in
`boundary/platform/mod.rs` sotto `#[cfg(...)]`, con la stessa API pubblica di `win32`:

| Modulo | Cosa deve offrire | Su Windows | Candidati portabili |
|---|---|---|---|
| `gfx` | `Renderer` (font, metriche cella, frame), `Draw` (rettangoli, testo, glifi del terminale, forme), `Font`, `TextLayout`, `TextRun` | Direct2D + DirectWrite | wgpu + glyphon, Skia, Core Graphics/Core Text, Cairo/Pango |
| `window` | `run`, `Window` (ridisegno, timer, cattura del mouse, titolo, IME, dialoghi), `mods` | Win32 | winit + rfd, AppKit, GTK |
| `pty` | `Pty`, `Spawn`, `Job` | ConPTY + Job Object | `openpty`/`forkpty`, portable-pty |
| `clipboard` | `get_text`, `set_text` | `CF_UNICODETEXT` | arboard |
| `browser` | pannello del browser di debug | WebView2 | wry (WKWebView, WebKitGTK) |
| `sandbox` | `Sandbox`, `Spec` (Linux sandbox: unkernel, output nell'`Inbox` come la PTY) | WebView2 nascosto + file inclusi | stessa pagina host in wry (JSPI: Chromium; WebKit non ancora) |
| `sound` | suoni di notifica | `PlaySoundW` | rodio, cpal |
| `http` | `send(&Call) -> Reply` (metodo, header, corpo, header di risposta, qualunque stato) e `get` | WinHTTP | ureq, reqwest, NSURLSession, libcurl |
| `watch` | `watch(dir, callback) -> Option<Watch>`: percorsi creati, eliminati, rinominati nella cartella e nelle sottocartelle, fermato distruggendo `Watch` | `ReadDirectoryChangesW` sovrapposto | notify, inotify, FSEvents |
| `secrets` | `get`, `set`, `delete` di un segreto per chiave (password delle connessioni SQL) | Gestione credenziali (`CredReadW`/`CredWriteW`/`CredDeleteW`, `CRED_TYPE_GENERIC`) | Keychain (security-framework), Secret Service (libsecret), keyring |
| `os` | processi senza console, fuso orario, distribuzioni WSL, canale hook → finestra, processi in esecuzione e discendenti (`running_pids`, `process_tree`) | `CREATE_NO_WINDOW`, `GetTimeZoneInformation`, registro, `WM_COPYDATA`, ToolHelp | flag vuoti, `localtime_r`, nessuna distribuzione, socket Unix, `/proc` |

Su un sistema senza adattatore la compilazione si ferma con un `compile_error!` che rimanda a
questo contratto.

Restano legati a Windows, fuori da `platform`, solo dati e convenzioni: le cartelle
`%APPDATA%`/`%LOCALAPPDATA%` in `config`, `persist`, `usage`, `sessions` e `statusline`, e i nomi delle shell
(PowerShell, WSL) in `programs`. Un port li sostituisce con le cartelle e le shell del proprio
sistema.

## Architetture: ARM64

Il codice non contiene assunzioni sull'architettura (nessun assembly, nessun `cfg(target_arch)`);
il manifest dichiara `processorArchitecture="*"`. libghostty-vt è compilata da Zig, che fa la
cross-compilazione da solo. Build per Windows ARM64:

```powershell
rustup target add aarch64-pc-windows-msvc
.\scripts\build-arm64.ps1 -Check
.\scripts\build-arm64.ps1
```

La build completa richiede anche i "MSVC ARM64 build tools" di Visual Studio (linker e librerie);
`-Check` no.
