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
