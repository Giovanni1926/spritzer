# Spritzer — scelte tecnologiche e stato delle feature

Documento vivo: va aggiornato a ogni feature completata o decisione presa.
Piano completo e milestone: [PLAN.md](PLAN.md). Protocollo `hc` (storico, non più usato): [hc-protocol.md](hc-protocol.md).

Ultimo aggiornamento: 2026-12-11

---

## 1. Scelte tecnologiche

| Area | Scelta | Perché | Alternative scartate |
|---|---|---|---|
| Forma dell'app | GUI nativa Windows | Minimo uso di RAM/CPU | TUI (scartata dall'utente), Electron/Tauri/webview (troppa RAM) |
| Linguaggio | Rust stable 1.100, edition 2024, target MSVC | Nessun runtime/GC, binario unico, ottimo binding Win32 | — |
| Finestra e input | Win32 via crate `windows` 0.101 | Zero dipendenze di runtime, accesso diretto a DPI, clipboard, IME, flash taskbar | winit (layer in più) |
| Rendering | Direct2D (`ID2D1HwndRenderTarget`) + DirectWrite | Già caricati dal sistema; font fallback, ClearType, DPI per-monitor gratis (stessa base di Windows Terminal) | wgpu (pipeline/shader propri, più RAM) |
| Strategia di disegno | Solo su `WM_PAINT`, nessun loop continuo | CPU ~0% a riposo | Render loop a frame fissi |
| Emulazione terminale | `libghostty-vt` 0.2.2 (motore di Ghostty) | Emulatore VT completo e veloce; scelta indicata dall'utente | `vt100` crate (fallback previsto, non servito) |
| Build libghostty | Zig **0.15.2** (non 0.16), link statico | Versione richiesta da `libghostty-vt-sys` | — |
| Runtime terminali/agenti | **ConPTY locale** (`src/pty/conpty.rs`): `CreatePseudoConsole` + `CreateProcessW` con `STARTUPINFOEXW`; tutti i processi in un Job Object con `KILL_ON_JOB_CLOSE` | Nessun processo esterno da installare; chiudendo la finestra (o in caso di crash) shell e agenti terminano | herdr-core (`hc`), rimosso |
| Trasporto | Due pipe anonime per pane (input/output della pseudo console); input scritto direttamente dal thread UI, risposte del terminale (DA, OSC 10/11, `CSI t`, `?996n`) generate da libghostty e scritte nella stessa pipe | Nessun protocollo intermedio | JSON-RPC framed verso `hc` |
| Threading | UI thread (finestra + VT, perché i tipi libghostty sono `!Send`) + per ogni pane un thread lettore e un thread che attende l'uscita del processo (stack 64 KiB); accodano in `pty::Inbox` e svegliano la UI con `PostMessageW(WM_PTY)`. Oltre 4 MiB in coda i lettori aspettano | Nessun runtime async, poca memoria | tokio, IOCP |
| Stato agenti e cartella | Scanner OSC sui byte in arrivo (`term/osc.rs`): OSC 7 e OSC 9;9 per la cartella, OSC 7501 per lo stato; in mancanza, app dal programma avviato o dal titolo e stato di Claude Code dallo spinner del titolo | libghostty non espone OSC 9;9 e 7501 | Eventi `hc` |
| Persistenza layout | `%APPDATA%\spritzer\layout.json` (workspace, layout, cartella e programma di ogni pane, nomi, sidebar), scrittura atomica temp + rename | Al riavvio ogni pane riparte con un processo nuovo nella sua cartella e con lo stesso programma | `doc.get`/`doc.set` di `hc` |
| Configurazione | TOML in `%APPDATA%\spritzer\config.toml`, salvataggio atomico | Leggibile e modificabile a mano | Registro di Windows |
| Suoni | `PlaySoundW` con alias di sistema Windows o file `.wav` | Nessuna dipendenza audio | Crate audio dedicati |
| Icona e manifest | `embed-resource`: icona, Common Controls v6, DPI PerMonitorV2, code page UTF-8 | — | — |
| Editor di file | Editor proprio disegnato con Direct2D/DirectWrite nella finestra principale (`src/explorer/editor.rs`, `buffer.rs`) + evidenziazione con tokenizer scritto a mano riga per riga (`syntax.rs`: Rust, TOML/INI, JSON, Markdown, Python, JS/TS, C/C++, C#, Go, Java/Kotlin, PowerShell, YAML, HTML/XML, CSS, shell, batch); colori dalla palette ANSI del tema; nel pannello laterale accanto all'explorer | Nessuna dipendenza né controllo figlio (niente problemi di focus/prefix come col RichEdit), integrazione completa coi temi (anche chiari) e col font dell'app, scrollbar a tema, binario +~100 KB, RAM trascurabile | RichEdit (brutto, scrollbar di sistema, colori non per token), Scintilla+Lexilla (ottimo ma ~1-1,5 MB di C++ da compilare, finestra figlia con gli stessi problemi di focus, scrollbar e stili da rifare a messaggi), syntect/two-face (+0,6-0,9 MB di grammatiche, regex a runtime), tree-sitter (una grammatica C per linguaggio, centinaia di KB ciascuna) |
| Profilo release | `lto="fat"`, `codegen-units=1`, `panic="abort"`, `strip=true` | Binario piccolo (~2,2 MB) | — |
| Limiti Claude Code (5h/settimana) | Bridge `statusLine`: `spritzer.exe statusline` (stesso binario, sottocomando) salva il JSON di Claude Code in `%LOCALAPPDATA%\spritzer\cc\<session_id>.json` e poi esegue la statusLine precedente dell'utente; collegamento esplicito dalle impostazioni con backup di `~/.claude/settings.json`. `serde_json` con feature `preserve_order` (indexmap) per riscrivere settings.json senza riordinare le chiavi | `rate_limits` esiste solo nel JSON della statusLine; un eseguibile `windows_subsystem="windows"` riceve comunque stdin/stdout via pipe (verificato da bash, pwsh, powershell 5), quindi niente secondo binario | Binario separato `spritzer-statusline`; modifica testuale di settings.json |
| Git e worktree | Comando `git` del PATH in processi senza finestra (`CREATE_NO_WINDOW`, `--no-optional-locks`), thread `git` che ogni 3 s legge `HEAD` delle cartelle dei workspace e, solo con l'explorer visibile, esegue `git status --porcelain=v2`; risultati alla UI con `WM_GIT` (`WM_APP+0x60`) | Nessuna dipendenza; `--no-optional-locks` evita di contendere `index.lock` agli agenti nello stesso repository | libgit2/gix (dipendenza pesante), `ReadDirectoryChangesW` su `.git` (più complesso, poco guadagno) |

### Ambiente di sviluppo
- `. .\dev.ps1` imposta PATH (cargo, Zig 0.15.2) e `CARGO_TARGET_DIR=C:\dev\target\spritzer` (fuori da OneDrive).
- Le dipendenze Zig di libghostty sono nella cache di Zig (`%LOCALAPPDATA%\zig\p`); alcune sono state scaricate a mano in `C:\dev\zig-deps` e aggiunte con `zig fetch` perché la rete aziendale blocca il fetch di Zig.

---

## 2. Feature implementate

Legenda: ✅ verificata dall'utente · 🧪 compilata e coperta da test, da verificare a mano · 🚧 in corso

### Terminali e pane
| Feature | Stato | Dove |
|---|---|---|
| Finestra nativa con un terminale (I/O, colori, cursore, resize, DPI) | ✅ | `app.rs`, `term/pane.rs`, `render/text.rs` |
| Split stile tmux verticale/orizzontale, il nuovo pane si apre nella cartella del pane attivo | 🧪 | `layout/tree.rs`, `App::split` |
| Focus con frecce, resize con Alt/Ctrl+frecce, zoom, swap, chiusura pane | 🧪 | `layout/tree.rs` |
| Click su un pane per dargli il focus | 🧪 | `App::on_click` |
| Scorrimento: rotella sul pane sotto il puntatore, `Shift+PgSu/PgGiù`; nei programmi a schermo intero invia mouse SGR/X10 o frecce | 🧪 | `App::on_wheel`, `VtPane::scroll` |
| Incolla con `Ctrl+Shift+V` (bracketed paste se il programma lo chiede) | 🧪 | `App::paste` |
| Tasti speciali codificati con l'encoder di libghostty (modalità cursore applicazione ecc.) | ✅ | `App::on_key_down` |
| Risposte del terminale (DA, XTVERSION, colori OSC 10/11, dimensioni `CSI t`, schema colori) scritte nell'input del pane | 🧪 | `App::drain_inbox`, `VtPane::new` |

### Tab, workspace e persistenza
| Feature | Stato | Dove |
|---|---|---|
| Tab: nuova, successiva/precedente, `1-9`, chiusura, click sulla barra, pulsante `+` | 🧪 | `App::new_tab`, `switch_tab`, `close_tab` |
| Salvataggio di tab, layout, cartella e programma dei pane in `%APPDATA%\spritzer\layout.json` | 🧪 | `App::save`, `persist.rs` |
| Riapertura: workspace e layout ricreati con processi nuovi (nessuno storico) | 🧪 | `App::restore` |

### Agenti
| Feature | Stato | Dove |
|---|---|---|
| Sidebar "Terminali e agenti": stato, app, titolo, indirizzo, tab e cartella di ogni pane | 🧪 | `App::paint` |
| Stato agente da OSC 7501 (o dal titolo di Claude Code) e cartella corrente da OSC 7 / 9;9 | 🧪 | `term/osc.rs`, `App::drain_inbox` |
| Bordo del pane e pallino della tab colorati per stato (working/blocked/done) | 🧪 | `state_color` |
| Flash della taskbar quando un agente attende input e la finestra non è in primo piano | 🧪 | `flash_if_background` |
| Suoni configurabili per "agente ha finito" e "agente attende input", opzione "solo se non sto guardando quel pane" | 🧪 | `sound.rs`, `App::set_state` |

### Aspetto e impostazioni
| Feature | Stato | Dove |
|---|---|---|
| Pannello impostazioni (`Ctrl+,`, `Ctrl+B ,`, ingranaggio ⚙) | 🧪 | `App::settings_*` |
| 8 temi (Catppuccin Mocha/Latte, Dracula, One Dark, Gruvbox Dark, Tokyo Night, Solarized Dark, GitHub Light), barra del titolo chiara/scura automatica | 🧪 | `theme.rs`, `apply_window_theme` |
| Scelta del font tra i monospazio installati, dimensione con `Ctrl+=`/`Ctrl+-`/`Ctrl+0` | 🧪 | `Renderer::monospace_fonts` |
| Icona: bicchiere di spritz con `>_` | ✅ | `assets/`, `tools/make-icon.ps1` |

### Tasti (prefisso `Ctrl+B`, stile tmux)
`%` o `|` split verticale · `"` o `-` split orizzontale · frecce focus · `Alt`/`Ctrl`+frecce resize · `z` zoom · `x` chiudi pane · `o` scambia · `c` nuova tab · `n`/`p` tab successiva/precedente · `1-9` vai alla tab · `&` chiudi tab · `s` mostra/nascondi sidebar · `,` impostazioni · `Ctrl+B` due volte invia `Ctrl+B` al terminale.

---

## 3. Da fare

| Milestone | Contenuto |
|---|---|
| 5 | Launcher dei template agenti (`Ctrl+B Spazio`) e macchine remote via SSH |
| 6 | Pannello usage: limiti 5h/settimanali e costi per Claude Code (bridge statusLine + transcript) e Codex (rollout JSONL) |
| 6b | File explorer a destra che segue la cartella del pane attivo, editor RichEdit, anteprima Markdown |
| 7 | Selezione e copia (`Ctrl+Shift+C`), copy mode, IME, trascinamento dei divisori, keymap da TOML |

Misure ancora da fare: RAM della build release con 1 e 8 pane (obiettivo < 35 MB).

---

## 4. Misure

| Data | Build | Misura |
|---|---|---|
| 2026-12-11 | release | `spritzer.exe` 2,2 MB |
| 2026-12-11 | debug | Working set ~16 MB all'avvio con un pane |
| 2026-12-11 | release, ConPTY | `spritzer.exe` 2,5 MB; con un pane pwsh: working set ~73 MB, privata ~56 MB, 9 thread (da capire quanto è driver Direct2D) |

## 5. Storico decisioni

- Scartata la TUI: l'utente vuole una GUI nativa per ridurre al minimo la RAM.
- Scartati Electron/Tauri: webview troppo pesante.
- Motore VT `libghostty-vt`, come herdr.
- Zig 0.15.2 invece di 0.16: richiesto da `libghostty-vt-sys` 0.2.2.
- Toolchain installata senza winget (bloccato): `rustup-init.exe` e zip di Zig verificati con SHA256.
- Bug Ctrl+B: il carattere generato da Ctrl+B annullava il prefisso. Risolto scartando il WM_CHAR dei tasti già gestiti (`eat_char`, `PeekMessageW`).
- Bug scorrimento: la vista scorreva ma le righe non venivano ridisegnate. Risolto forzando un ridisegno completo dopo lo scroll.
- Rimosso hc su richiesta dell'utente: spritzer gestisce da solo i terminali con ConPTY. Accettato che chiudendo la finestra shell e agenti terminino, che non ci sia storico al riavvio e che non ci siano macchine remote SSH. Layout in `layout.json` locale; stato agenti e cartella letti dallo stream (OSC 7501, OSC 7, OSC 9;9); eliminati `src/hc/`, `spritzer probe` e `SPRITZER_HC_SESSION`.
- Editor di file rifatto (2026-12-11): il RichEdit è sostituito da un editor disegnato da spritzer con evidenziazione scritta a mano (vedi tabella scelte), e l'editor non copre più i pane: sta nel pannello laterale fra i terminali e l'explorer, largo il 45% (trascinabile, `editor_width` in `config.toml`). Confrontati Scintilla/Lexilla, syntect/two-face e tree-sitter: scartati per peso del binario e integrazione coi temi; IME gestito col caret di sistema (posizione della finestra di composizione).
- Menu a comparsa e sidebar comprimibile (2026-12-11): i `TrackPopupMenu` di sistema sono sostituiti da un menu disegnato dall'app con i colori del tema (`src/ui/menu.rs`), scelto come overlay nella finestra principale e non come finestra popup (un solo render target, nessun focus/capture da gestire, scelta restituita in modo asincrono via `MenuEvent`); non può uscire dai bordi della finestra. Sidebar: `Ctrl+B s` espande/comprime, `Ctrl+B S` nasconde/mostra; stato in `layout.json` (`sidebar_ui`, default compatibile).
