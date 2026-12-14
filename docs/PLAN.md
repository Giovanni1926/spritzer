> **Nota (2026-12-11):** herdr-core (`hc`) è stato rimosso su richiesta dell'utente. I terminali girano in ConPTY gestite da spritzer (`src/boundary/platform/win32/conpty.rs`), il layout è in `%APPDATA%\spritzer\layout.json`, stato agenti e cartella si leggono dallo stream (OSC 7501, OSC 7, OSC 9;9). Le parti del piano che parlano di `hc` sono storiche. Vedi [STATO.md](STATO.md).

# Spritzer — piano

## Context
Vogliamo **spritzer**: un'**app desktop nativa Windows** (finestra propria, GUI) per far girare più terminali/agenti AI in pane splittabili stile tmux, usando **herdr-core (`hc`)** come runtime per il ciclo di vita dei terminali/agenti. Obiettivo primario: **minimo impatto su RAM/CPU** (target ~20–35 MB RSS con 8 pane, ~0% CPU idle). La cartella `spritzer/` è vuota (nessun codice, non è un repo git).

Decisioni prese con l'utente:
- **Forma**: GUI nativa Windows (no Electron/Tauri/webview, no TUI).
- **Motore VT**: `libghostty-vt` (stesso motore di herdr ≥0.4); spritzer disegna la griglia celle.
- **Integrazione**: client **JSON-RPC 2.0** del server `hc` (processi/PTY vivono in hc, spritzer è solo UI).
- **MVP**: pane split tmux + sidebar stato agenti + workspace/tab con layout salvati + launcher template agenti + macchine remote SSH.
- **Keybinding**: configurabili in TOML, default prefix `Ctrl+b` stile tmux.
- **Usage/crediti**: pannello con limiti residui e info extra per **Claude Code** e **Codex** (vedi sezione dedicata).

## Perché Win32 + Direct2D/DirectWrite (e non wgpu/winit)
- È lo stack più leggero per una finestra GPU-accelerata su Windows: niente runtime grafico cross-platform, niente shader/pipeline propri; D2D/DWrite sono già caricati dal sistema (DWM).
- DirectWrite dà gratis: font fallback (emoji, CJK), ClearType, DPI per-monitor, metrica monospace. È la stessa base di Windows Terminal.
- IME, clipboard, drag&drop, notifiche toast, dark mode titlebar: API native via crate `windows`.
- Rendering **solo su evento** (WM_PAINT quando dirty): nessun loop continuo → CPU ~0% idle.

## Stack
| Ruolo | Scelta |
|---|---|
| Linguaggio | Rust stable (edition 2024), target `x86_64-pc-windows-msvc` |
| Finestra/input | crate `windows` (Win32: `CreateWindowExW`, message loop, `WM_KEYDOWN/WM_CHAR`, mouse, `WM_DPICHANGED`, IMM32 per IME) |
| Rendering | Direct2D (`ID2D1HwndRenderTarget` o DeviceContext+DXGI flip swapchain) + DirectWrite (`IDWriteTextFormat`, glyph run per run di stile) |
| Emulazione VT per pane | `libghostty-vt` 0.2 (+ `-sys`, build via **Zig 0.16**, link statico) |
| IO verso hc | thread worker con `tokio` current_thread (feature minime: `net`, `io-util`, `process`, `sync`, `time`, `macros`); sveglia la UI con `PostMessageW(WM_APP)` |
| JSON-RPC | `serde` + `serde_json`, client scritto a mano (line/framed) |
| Trasporto | named pipe di `hc`; fallback subprocess `hc connect` (stdin/stdout). Remote: `hc machine` / `ssh host hc connect` |
| Config | `toml` → `%APPDATA%\spritzer\config.toml` |
| Notifiche | toast WinRT (`Windows.UI.Notifications` via crate `windows`) quando un agente passa a `blocked`; flash taskbar (`FlashWindowEx`) |
| Log | `tracing` + `tracing-appender` su file |
| Release | `lto="fat"`, `codegen-units=1`, `panic="abort"`, `strip=true`, `#![windows_subsystem="windows"]`, manifest con DPI awareness PerMonitorV2 + Common Controls v6 |

Prerequisiti dev: Rust (MSVC), Zig 0.16, `hc` (`irm https://releases.herdr.dev/core/install.ps1 | iex`), Git for Windows (`sh` per i template hc). `CARGO_TARGET_DIR` fuori da OneDrive (es. `C:\dev\target\spritzer`).

## Architettura
Single crate binaria `spritzer`. Due thread: **UI thread** (message loop Win32 + render) e **IO thread** (tokio, client hc). Comunicazione: `std::sync::mpsc`/`crossbeam-channel` IO→UI + `PostMessageW` per sveglia; canale tokio UI→IO per comandi/input.

```
src/
  main.rs            // DPI awareness, config, spawn IO thread, crea finestra, message loop
  hc/
    transport.rs     // named pipe o subprocess `hc connect`; auto `hc server start` se assente
    rpc.rs           // JSON-RPC: id, pending map, notifiche, `hello{framed:true}`
    api.rs           // terminal.list/attach/run/send/kill/resize, doc.get/set, events, templates, machines
    worker.rs        // loop IO thread: inoltra output pane/eventi alla UI, esegue comandi della UI
  term/
    pane.rs          // Terminal libghostty-vt per pane: feed bytes, resize, scrollback, dirty rows
  layout/
    tree.rs          // albero split (H/V, ratio), focus, zoom, resize, swap; serde per persistenza
    workspace.rs     // workspace -> tab -> layout tree; pane -> indirizzo hc (`t7`, `box/t3`)
  win/
    window.rs        // WndProc, dispatch messaggi, titlebar dark, resize/DPI, clipboard, IME (IMM32)
    input.rs         // keymap TOML + prefix state machine; WM_KEYDOWN/WM_CHAR -> byte VT (modi app-cursor, bracketed paste)
    mouse.rs         // click focus, drag bordi split, selezione testo, wheel scrollback, mouse reporting VT
  render/
    d2d.rs           // device/target, brush cache, gestione device-lost
    text.rs          // DirectWrite: font monospace, metrica cella, glyph run per run di stile, fallback
    grid.rs          // griglia libghostty-vt -> rettangoli bg + testo fg + cursore + selezione (solo righe dirty)
    chrome.rs        // tab bar, sidebar agenti, status bar, bordi pane, palette (tutto disegnato in D2D)
  usage/
    mod.rs           // modello comune: Provider, Window{used_pct, resets_at, window_min}, SessionInfo{model, ctx_pct, cost, tokens}
    watch.rs         // file watcher (crate `notify`, ReadDirectoryChangesW) + tail incrementale dei JSONL (offset per file)
    claude.rs        // statusLine bridge + transcript JSONL (+ endpoint OAuth opzionale)
    codex.rs         // rollout JSONL `token_count`/`rate_limits` (+ app-server opzionale)
  ui/
    usage_panel.rs   // barre 5h/settimanale con countdown reset, costo/token oggi, per sessione
    sidebar.rs       // modello: terminali per macchina + badge working/blocked/done (OSC 7501 via eventi hc)
    palette.rs       // command palette / launcher template (`hc templates`), scelta macchina
  files/
    tree.rs          // albero lazy, ignore/.gitignore, watcher cartelle espanse, operazioni file
    cwd.rs           // risoluzione cwd del pane (hc / OSC 7 / iniziale)
  editor/
    richedit.rs      // wrapper controllo RichEdit nativo: load/save, dirty, find, encoding/EOL
    markdown.rs      // pulldown-cmark -> blocchi -> layout DirectWrite (preview)
  config.rs
```

### Flussi chiave
- **Avvio**: IO thread connette `hc` (o lo avvia) → `hello` → `doc.get("spritzer/layout")` → UI ricrea workspace; ogni pane fa `terminal.attach`; terminale sparito → placeholder con "respawn".
- **Split/nuovo pane**: `terminal.run` (shell o template) → attach → nodo nel layout tree → `doc.set` layout (con `version`, retry su `conflict`).
- **Output**: bytes → `pane.feed()` (sul UI thread, o pre-parsing nell'IO thread se serve) → dirty → `InvalidateRect` → WM_PAINT ridisegna solo pane/righe dirty, coalescendo a max ~60fps.
- **Input**: tastiera → keymap (prefix) oppure encode VT → comando `send` al pane focalizzato. Resize finestra/split → ricalcolo celle → resize libghostty-vt + resize hc.
- **Stato agenti**: eventi hc → badge sidebar/tab; `blocked` → toast + flash taskbar + bordo pane evidenziato.
- **Chiusura finestra**: i processi restano in `hc` (equivalente detach); riapertura ripristina tutto.

### Usage e crediti (Claude Code + Codex)
Tutto locale e a eventi (file watcher, nessun polling continuo); le fonti non documentate sono opzionali e disattivate di default.

**Claude Code**
- *Fonte principale (documentata)*: **statusLine bridge**. `spritzer.exe statusline` è un sottocomando che Claude Code invoca come `statusLine.command`: legge il JSON da stdin, lo salva atomicamente in `%LOCALAPPDATA%\spritzer\cc\<session_id>.json` e poi esegue/stampa la statusline precedente dell'utente (chaining, così non la perdiamo). Installazione opt-in da Impostazioni con backup di `~/.claude/settings.json`. Campi usati: `rate_limits.five_hour/seven_day.{used_percentage,resets_at}` (Pro/Max), `cost.total_cost_usd`, `context_window.used_percentage`, `model.display_name`, `workspace.current_dir`, `session_id`.
- *Storico*: tail dei transcript `%USERPROFILE%\.claude\projects\**\*.jsonl` (rispetta `CLAUDE_CONFIG_DIR`) → token per sessione/giorno da `message.usage` (dedupe per message id) e costo stimato con tabella prezzi in config. Schema non documentato: parser tollerante.
- *Opzionale, non documentato*: polling lento (es. ogni 5 min, solo a finestra visibile) di `api/oauth/usage` con il token di `.credentials.json`, per vedere i limiti anche senza sessioni attive. Disattivato di default, dietro feature cargo `oauth-usage`, con avviso in UI.
- Utenti API key (Console): nessun endpoint documentato per il credito prepagato → mostriamo solo costo stimato; Admin API cost report come post-MVP.

**Codex**
- *Fonte principale*: tail di `%USERPROFILE%\.codex\sessions\**\rollout-*.jsonl` (rispetta `CODEX_HOME`): eventi `token_count` con `rate_limits.primary/secondary.{used_percent, window_minutes, resets_at|resets_in_seconds}` (5h e settimanale), token totali/ultimo turno, modello. Parser tollerante ai nomi campo (snake/camelCase). All'avvio legge solo gli ultimi 7 giorni.
- *Opzionale*: lettura via `codex app-server` (rate limits on-demand) dietro feature flag.

**UI**
- Pannello "Usage" in sidebar: per provider barra 5h + barra settimanale, countdown al reset, costo/token di oggi, piano rilevato.
- Header di ogni pane agente: modello, % contesto usato, costo sessione (associazione pane↔sessione tramite `cwd` + `session_id`; se `hc run` supporta env, inietta `SPRITZER_PANE` nel processo).
- Soglie configurabili (default 80% / 95%) → toast + colore barra; icona tray con % più alta.

### File explorer (pannello destro) + editor + preview Markdown
- **Cartella seguita**: quella del pane focalizzato. Fonte in ordine: campo cwd esposto da `hc` (se presente) → **OSC 7** (`file://host/path`) intercettato nel flusso del pane → cwd iniziale del `terminal.run`. Per pwsh/bash/zsh: snippet di shell integration (installabile da Impostazioni) che emette OSC 7 a ogni prompt. Cambio focus/`cd` → explorer si riposiziona (con "pin" per bloccarlo). Pane remoti: listing via `hc file`/`hc exec --on m` (MVP: solo locale, remoto in sola lettura).
- **Albero**: lazy (si leggono solo cartelle espanse), crate `ignore` per rispettare `.gitignore` (toggle file nascosti), watcher `notify` solo sulle cartelle espanse, disegnato in D2D come il resto del chrome. Azioni: apri, nuovo file/cartella, rinomina, elimina (cestino via `SHFileOperationW`/`IFileOperation`), copia percorso, "apri terminale qui" (`terminal.run` con cwd).
- **Editor**: click su file → tab editor nell'area pane (è un nodo del layout tree come i terminali, quindi splittabile). Controllo nativo **RichEdit** (`msftedit.dll`, modalità plain text, font monospace, undo/redo, Ctrl+F, Ctrl+S, indicatore modificato, conferma su chiusura). Rilevamento modifica esterna su disco → prompt reload. File binari/oltre soglia (es. 5 MB) → sola lettura/avviso. Encoding UTF-8 (BOM preservato), line ending preservati.
- **Markdown**: per `.md` toggle Edit / Preview / Split (`Ctrl+Shift+V`). Preview = `pulldown-cmark` (GFM: tabelle, task list, strikethrough) → layout proprio con DirectWrite (titoli, paragrafi, liste, citazioni, blocchi codice monospace, link apribili, tabelle semplici; immagini locali via WIC in post-MVP). Nessun webview. Aggiornamento live mentre si scrive (debounce ~150 ms).

### Tenere bassa la RAM
- Pane in tab non visibili: nessuna risorsa di rendering, solo stato VT.
- Scrollback limitato e configurabile (default 5k righe/pane).
- Una sola `IDWriteTextFormat` per stile (regular/bold/italic), brush cache per colore usato.
- Nessuna immagine/asset bitmap; UI chrome disegnata con primitive D2D.

### Keymap di default (prefix `Ctrl+b`)
`%` split verticale · `"` split orizzontale · frecce focus · `Alt+frecce` resize · `z` zoom · `x` chiudi pane · `c` nuova tab · `n/p` tab · `w` workspace · `s` toggle sidebar · `Space` palette/launcher · `[` copy mode · `d` nascondi finestra (processi restano vivi). Più scorciatoie native: `Ctrl+Shift+C/V` copia/incolla, `Ctrl+=/-` zoom font.

## Milestone
0. **Spike di rischio**: (a) build `libghostty-vt` statico su Windows/MSVC con Zig 0.16; (b) `hc schema` → verifica named pipe, framed mode, payload di `terminal.attach` e resize. Se (a) fallisce → `VtEngine` trait con fallback temporaneo `vt100`.
1. Finestra Win32 + D2D/DWrite che renderizza **un** pane attaccato a hc (I/O, resize, colori, cursore, DPI).
2. Layout tree: split/focus/zoom/resize con tastiera e drag bordi; keymap TOML.
3. Tab/workspace + persistenza layout via `doc.set`.
4. Sidebar stato agenti + toast/flash su blocked.
5. Palette launcher template + macchine remote.
6. Usage panel: statusLine bridge Claude Code + parser rollout Codex + transcript storico; soglie e toast.
6b. File explorer destro (cwd del pane via OSC 7/hc) + editor RichEdit + preview Markdown.
7. Selezione/clipboard, copy mode, scrollback, IME, polish. (Opzionali: endpoint OAuth Claude, app-server Codex.)
8. **0.1.0 pubblica**: licenza Apache-2.0 (LICENSE, NOTICE, THIRD-PARTY-NOTICES.md), VERSIONINFO, runtime C statico, `install.ps1`/`uninstall.ps1` per utente (`irm …/releases/latest/download/install.ps1 | iex`), sorgenti GPL di unkernel allegati, workflow `release.yml` con release in bozza. Prima di pubblicare: controllo dei segreti nella storia git, repo pubblico, tag `v0.1.0`.

## Feature candidate post-MVP
Broadcast input a più pane · ricerca nello scrollback · catene "quando l'agente X è done, lancia Y" (`hc wait`) · temi · icona nel system tray con stato aggregato degli agenti · session picker multi-`HC_SESSION` · avvio all'accesso a Windows.

## Verifica
- `cargo build --release`; misurare Working Set/Private Bytes con 1 e 8 pane (target < 35 MB) e CPU idle via Task Manager / `Get-Process spritzer`.
- Test unitari: `layout/tree.rs` (split/close/resize/serde roundtrip), `win/input.rs` (keymap + encode VT), `hc/rpc.rs` con transport mock.
- Integrazione con `hc` reale: avvio → split → `hc ls` mostra i terminali → chiudi finestra → riapri → layout e contenuto ripristinati.
- Stato agenti: in un pane `printf '\e]7501;state=blocked:app=test\e\\'` → badge blocked + toast.
- Usage: test unitari dei parser con fixture JSONL (Claude transcript, Codex rollout, payload statusLine) incl. campi mancanti/varianti; manuale: avviare Claude Code e Codex in due pane, verificare che barre 5h/settimanale coincidano con `/usage` (Claude) e `/status` (Codex), e che la statusline originale dell'utente continui a comparire.
- Manuale: Claude Code da template (working→blocked→done), app full-screen (vim/htop: alternate screen, mouse, truecolor), cambio DPI spostando la finestra tra monitor, IME/accenti italiani.
