<p align="center">
  <img src="assets/spritzer-256.png" alt="Spritzer" width="160">
</p>

<h1 align="center">Spritzer</h1>

<p align="center"><em>Un'app desktop nativa per Windows che fa girare più terminali e agenti AI (Claude Code, Codex) in pane splittabili stile tmux: leggera, in Rust, con Direct2D e niente webview.</em></p>

---

Ogni pane è una ConPTY locale con un emulatore VT (`libghostty-vt`). Oltre ai terminali ci sono tab e workspace con layout salvati, una sidebar con lo stato degli agenti, un pannello con i limiti d'uso residui, un file explorer e un browser di debug pilotabile via MCP.

## Installazione

In PowerShell (Windows PowerShell 5.1 o PowerShell 7), senza diritti di amministratore:

```powershell
irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1 | iex
```

L'installer scarica lo zip della release, ne verifica lo SHA-256 e installa in
`%LOCALAPPDATA%\Programs\spritzer`. Poi aggiunge la cartella al PATH dell'utente (serve ai
comandi `spritzer hook`, `statusline` e `mcp` usati da Claude Code e Codex), crea il collegamento
nel menu Start e la voce in «App installate». Per una versione precisa:

```powershell
& ([scriptblock]::Create((irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1))) -Version 0.1.2
```

**Requisiti**: Windows 10 1809 (build 17763) o successivo, x64; su ARM64 gira in emulazione.
Il browser di debug e la Linux sandbox richiedono
[Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/),
già presente su Windows 11. L'eseguibile non è firmato: la firma del codice arriverà in una
versione successiva.

**Disinstallazione**: Impostazioni → App → App installate → Spritzer, oppure

```powershell
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\spritzer\uninstall.ps1"          # tiene impostazioni e dati
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\spritzer\uninstall.ps1" -Purge   # cancella anche %APPDATA%\spritzer e %LOCALAPPDATA%\spritzer
```

## Privacy

Spritzer non raccoglie telemetria e non contatta server propri. Le connessioni di rete partono
solo da tue azioni: le pagine che apri nel browser di debug, le immagini remote di un'anteprima
Markdown, la rete della Linux sandbox (tramite un server Wisp locale su 127.0.0.1), le
connessioni SSH che avvii e gli agenti (Claude Code, Codex) che lanci nei terminali, con le loro
condizioni. Il pannello dei consumi legge solo file locali degli agenti. Impostazioni e dati
restano sul tuo PC, in `%APPDATA%\spritzer` e `%LOCALAPPDATA%\spritzer`.

## Licenza

Spritzer è software libero, distribuito sotto [licenza Apache 2.0](LICENSE)
(© 2026 Giovanni Balzano), senza garanzie. I componenti di terze parti inclusi nell'eseguibile
e le loro licenze sono in [NOTICE](NOTICE) e in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
Fra questi c'è la Linux sandbox di [unkernel](https://github.com/pithings/unkernel), con un kernel
Linux e BusyBox sotto GPL-2.0: i loro sorgenti sono allegati a ogni release.

## Compilare dai sorgenti

```powershell
. .\dev.ps1     # PATH, Zig, CARGO_TARGET_DIR fuori da OneDrive, uno per worktree
.\run.ps1       # compila in release e avvia (-Debug per la build di debug)
.\scripts\package.ps1   # asset di una release in dist\ (zip, install.ps1, SHA256SUMS.txt)
```

I prerequisiti sono in [deps.md](deps.md).

## Sito (GitHub Pages)

Il sito è nella cartella `site/` e viene pubblicato dal workflow `.github/workflows/pages.yml` a
ogni push su `main` che modifica `site/`. Per pubblicarlo su un fork va attivato a mano una volta:
Settings → Pages → Source: **GitHub Actions**.

## Documentazione

- [features/FEATURES.md](features/FEATURES.md): feature da fare (albero per dipendenze)
- [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md): feature implementate
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md): struttura del progetto, livelli Entity-Boundary-Control, scelte architetturali e tecnologiche, piano, stato e storico delle decisioni
- [docs/kb/](docs/kb/README.md): cosa fa Spritzer, area per area (knowledge base funzionale)
- [docs/studi/](docs/studi/): studi e approfondimenti
