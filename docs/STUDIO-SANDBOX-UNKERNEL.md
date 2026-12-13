# Studio: finestra «Linux sandbox» con unkernel

Ramo `sandboxing`, 2026-12-13. Domanda: si può aprire dal `+`, come un terminale, una finestra
con una sandbox Linux di [unkernel](https://github.com/pithings/unkernel) ([unkernel.dev](https://unkernel.dev))?

Risposta: sì, ed è già nel menu `+` come «Linux sandbox».

## Cos'è unkernel

- Un kernel Linux vero (7.3.8) compilato in un unico modulo WebAssembly, `unkernel.wasm`, con MMU.
- I programmi dell'ospite sono binari Linux **aarch64** non modificati, eseguiti da `kwemu`, una
  CPU aarch64 scritta in Zig e collegata al kernel. Non è un emulatore x86.
- Gira nel browser o in un runtime JS lato host. Serve **JSPI** (`WebAssembly.Suspending` /
  `WebAssembly.promising`).
- Pacchetto npm `unkernel`, CLI `unkernel` (`dist/cli.mjs`), `engines: node >= 24.20`.
- Distribuzioni: Alpine (~4 MB, predefinita), Debian 13 (~78 MB), `none` (busybox). Le immagini
  si scaricano al primo avvio in `~/.cache/unkernel`.
- Licenza del pacchetto: `MIT AND GPL-2.0-only` (SDK JS MIT, kernel e busybox GPL).

## Prove su questa macchina (Windows 11, x64)

| Runtime | Esito |
|---|---|
| Node 22.20 | ✗ `This engine has no JSPI`, anche con `--experimental-wasm-jspi` |
| Deno 2.9.7 (V8 15.0) | ✓ Alpine al prompt in meno di un secondo, `uname -a` → `Linux unkernel 7.3.8+ … aarch64` |
| Deno + `--mount C:\…\spritzer:/work:ro` | ✓ `ls /work` mostra il repo, `touch /work/x` → `Read-only file system` |
| Node ≥ 24.20 | non provato qui (non installato); è il runtime dichiarato dal pacchetto |

Il prompt di Alpine manda `ESC [6n` (posizione del cursore): spritzer risponde già, come per
le altre shell.

## Come è integrata

Il modo più semplice che funziona: unkernel è un programma da terminale, quindi si avvia in una
ConPTY come Claude Code, Codex o WSL.

- `Program::Sandbox` in `src/control/workspace.rs` (salvato in `layout.json` come `"sandbox"`).
- `src/boundary/system/programs.rs`:
  - il thread di rilevamento all'avvio cerca il runtime: `node --version` ≥ 24.20, altrimenti
    `deno` nel PATH o nelle cartelle note (WinGet, `~\.deno\bin`, …);
  - `sandbox_command` costruisce la riga di comando:
    - Node: `npx -y unkernel@<versione> --distro alpine --append quiet --mount <cartella>:/work:ro`
    - Deno: `deno run -A npm:unkernel@<versione> --distro alpine --append quiet --mount <cartella>:/work:ro`
  - senza runtime la voce è disattivata con la nota «serve Node 24.20+ o Deno».
- Icona `Icon::Sandbox` (cubo bianco su blu Alpine) in `src/boundary/ui/icons.rs`.
- Si esce con `poweroff` nella sandbox o `Ctrl+]`; il pane si chiude come per gli altri programmi.
- Nome fisso «Linux sandbox» nell'intestazione e nel titolo (`Program::label`): il titolo della
  console sarebbe il percorso di `cmd.exe`. Il kernel parte con `--append quiet` (con `--append`
  la distribuzione va indicata, quindi `--distro alpine`).

La versione del pacchetto è fissata in `UNKERNEL_PACKAGE`: unkernel pubblica versioni frequenti
e una nuova va provata prima di adottarla.

## Prova nell'app (2026-12-13, Deno 2.9.7)

Dal menu `▾` → «Linux sandbox»: Alpine al prompt in circa un secondo dentro il pane. Provati
`uname`, `ls /work` (cartella del pane), `touch /work/…` rifiutato (sola lettura), `/tmp`
scrivibile, `apk` che scarica pacchetti (rete TCP attiva; il `ping` ICMP no), `stty size`
che segue il resize del pane (52×80 → 52×161 con lo zoom), `top` a schermo intero, `poweroff`
che chiude il pane.

## Perché parte così in fretta

- Niente firmware, BIOS né bootloader: l'host chiama direttamente l'ingresso del kernel, che arriva
  a `/init` in circa 70-100 ms.
- Nessun hardware da sondare: i driver sono virtuali (`kwblk`, `kwnet`, `kwtty`…) e rispondono
  subito, senza attese di timeout come su una macchina vera.
- Il kernel è già WebAssembly: V8 lo compila al volo con il compilatore di base (Liftoff) e
  ottimizza dopo, in background.
- Immagine minuscola: Alpine è un erofs di 3,9 MB montato in sola lettura, con le modifiche in
  memoria; non si copia né si decomprime un disco.
- Init leggero: busybox e una shell, nessun servizio di sistema.
- Dal secondo avvio pacchetto e immagine sono in cache: non si scarica nulla.

## Alternative valutate

- **SDK JS (`createKernel`, `vm.spawn()`) in un processo Node/Deno ponte**: dà `resize` e
  `exec` programmatici, ma serve uno script JS da mantenere e distribuire. La CLI fa già da ponte
  verso il TTY, e la ConPTY propaga il resize.
- **Pagina web di unkernel nel WebView2**: il motore è Chromium (JSPI presente), ma bisogna
  ospitare kernel e immagini, serve un proxy Wisp per la rete e il terminale non sarebbe quello di
  spritzer (niente selezione, tab, stato, temi).
- **WSL**: già presente come programma a sé; unkernel ha il vantaggio di non richiedere
  virtualizzazione né privilegi, e di partire da zero a ogni apertura.

## Limiti e prossimi passi

- Primo avvio più lento: npm/Deno scaricano il pacchetto (~18 MB) e l'immagine Alpine (~4 MB),
  poi resta in cache.
- Isolamento: nessun mount oltre a `/work` in sola lettura, ma la rete è attiva (socket dell'host).
  Valutare `--no-net` come opzione.
- Programmi aarch64 emulati: il codice pesante va molto più lento che in nativo.
- Da fare: scelta della distribuzione e mount in scrittura nelle impostazioni; messaggio nel pane
  durante il primo download; provare Node 24.20+.

## Sandbox autonoma: unkernel nel WebView2 di spritzer

Richiesta: la sandbox deve funzionare senza installare né portarsi dietro Node o Deno (un
`deno.exe` sono 93 MB). spritzer usa già WebView2, cioè Chromium, che ha JSPI: basta l'SDK web di
unkernel.

### Prova (2026-12-13)

Pagina locale servita con supporto Range, aperta nel browser di debug di spritzer (WebView2
158, `Edg/158`):

- `checkJspi()` → `{ ok: true }`; `crossOriginIsolated` vero con COOP/COEP.
- `createKernel({ distro: "/alpine.erofs", memoryMiB: 512 })` pronto in 147 ms, Alpine al prompt.
- `vm.write("uname -m; echo $((6*7))\n")` → `aarch64`, `42`; `vm.resize(132, 40)` → `stty size`
  dice `40 132`.
- Modalità worker (`worker: true`, il kernel in un Web Worker): funziona, `echo worker-ok`.

### Cosa serve dell'SDK

Solo `dist/web.mjs`, `dist/_chunks/core.mjs` (più due chunk minuscoli caricati se servono),
`dist/unkernel.wasm` (kernel + initramfs) e l'immagine `alpine.erofs`.

| File | Byte | gzip -9 |
|---|---|---|
| `unkernel.wasm` | 13 346 400 | 4 994 257 |
| `core.mjs` | 1 108 248 | 301 852 |
| `web.mjs` | 518 984 | 168 655 |
| `alpine.erofs` | 4 046 848 | 3 971 234 |
| **Totale** | ~19 MB | **~9,5 MB** |

### Architettura proposta

```
pane (VtPane) ──write/resize──▶ App ──PostWebMessageAsString──▶ WebView2 nascosto
      ▲                                                        pagina host: un kernel
      └──── Inbox: Event::Output / Exited ◀── WebMessageReceived ◀── per pane (worker)
```

1. **Uscita del pane astratta**: oggi `PaneState` ha una `Pty` (ConPTY). Diventa un'uscita con due
   varianti, ConPTY e sandbox, con le stesse operazioni: scrivi, ridimensiona, chiudi, pid/etichetta.
   L'output arriva comunque nell'`Inbox` come `Event::Output` con la chiave del pane, quindi
   VT, selezione, stato e disegno non cambiano.
2. **Host WebView2 nascosto** (in `boundary/platform/win32`), creato alla prima sandbox: una
   pagina interna che carica l'SDK e tiene un kernel per pane in modalità worker (sandbox in
   parallelo, un crash del kernel ferma solo il suo pane).
3. **File serviti dall'app** con `WebResourceRequested` su un'origine interna
   (`https://unkernel.spritzer/`): risposte dai byte inclusi nell'exe, intestazioni COOP/COEP,
   `Range` per l'immagine. Niente server, niente porte aperte.
4. **Ponte**: output come stringa (byte → latin1/base64) con `chrome.webview.postMessage`;
   input e resize con `PostWebMessageAsString`. `vm.exited` → `Event::Exited`.
5. **`/work`**: l'SDK accetta un file system JS (`mounts`): uno in sola lettura che legge la
   cartella del pane tramite richieste all'origine interna, servite dall'app.
6. **Rete**: nel browser serve un proxy Wisp (WebSocket → TCP). L'app può fare da server Wisp
   locale su `127.0.0.1`; fino ad allora la sandbox è senza rete (più isolata).

### Distribuzione dei file

- **Inclusi nell'exe** (consigliato, «autonoma»): +9,5 MB compressi, exe da ~23 a ~33 MB;
  decompressi in memoria al primo avvio di una sandbox (es. `miniz_oxide`, Rust puro).
- In alternativa scaricati al primo uso (solo file di dati, nessun eseguibile): exe invariato ma
  serve internet la prima volta.

Licenze: kernel, busybox e Alpine sono GPL; includendoli nell'exe spritzer li distribuisce, quindi
vanno allegati i testi di licenza (GPL-2.0, MIT dell'SDK, `THIRD-PARTY.md` del pacchetto) e
l'indicazione di dove trovare i sorgenti della versione inclusa. È aggregazione (programmi
separati che girano nella VM), non collegamento: il codice di spritzer non diventa GPL.

## Implementazione (2026-12-13)

Scelta: file inclusi nell'exe. Il percorso con la CLI in ConPTY e Node/Deno è stato tolto.

| Pezzo | File |
|---|---|
| File di unkernel compressi + licenze | `assets/unkernel/` |
| Decompressione e tabella dei file serviti | `src/boundary/platform/win32/sandbox/assets.rs` |
| Thread, WebView2 nascosto, `WebResourceRequested`, ponte dei messaggi | `src/boundary/platform/win32/sandbox/mod.rs` |
| Pagina host: un kernel per pane, `HostFs` per `/work` | `src/boundary/platform/win32/sandbox/host.js` |
| `/work` in sola lettura lato app | `src/boundary/platform/win32/sandbox/fs.rs` |
| Rete: server Wisp v1 | `src/boundary/system/wisp.rs` |
| Pane con ConPTY o sandbox | `src/control/app.rs` (`PaneIo`) |

Exe release: da ~24 MB a 33,7 MB.

Provato nell'app: due sandbox insieme, `uname`, `ls /work`, `touch /work/x` rifiutato,
`wget http://example.com` (DNS su UDP e HTTP su TCP via Wisp), `stty size` uguale alla
dimensione del pane anche se il resize arriva durante il boot.

### Come viene disegnata

Il WebView2 della sandbox non si vede mai: non disegna niente. Il terminale è quello di
spritzer, come per PowerShell o Claude Code.

1. Il guest (busybox, la shell, `top`…) scrive sul suo terminale Linux (`hvc0`/kwtty). Sono
   byte con sequenze ANSI, gli stessi che manderebbe a un terminale vero.
2. Il kernel gira in un Web Worker del WebView2 nascosto; `vm.onOutput` consegna quei byte
   alla pagina host, che li manda all'app in base64 (`chrome.webview.postMessage`).
3. Il thread `spritzer-sandbox` li riceve (`WebMessageReceived`) e li accoda nell'`Inbox` con la
   chiave del pane: lo stesso punto in cui arriva l'output di una ConPTY.
4. Il thread UI svuota l'`Inbox` e passa i byte a `VtPane` (libghostty-vt), che interpreta le
   sequenze e aggiorna la griglia di celle.
5. Il renderer Direct2D/DirectWrite di spritzer disegna la griglia: glifi, colori del tema,
   cursore, selezione, scrollback.

Al contrario, i tasti premuti nel pane diventano byte (encoder di libghostty), vanno alla pagina
con `PostWebMessageAsJson` e al kernel con `vm.write`; il resize del pane arriva con
`vm.resize`, che manda SIGWINCH alla shell.

