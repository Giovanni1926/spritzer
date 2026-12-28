<p align="center">
  <img src="assets/spritzer-256.png" alt="Spritzer" width="160">
</p>

<h1 align="center">Spritzer</h1>

<p align="center"><a href="README.md">English</a> · Italiano</p>

Spritzer è un'app desktop per Windows per chi lavora con i terminali e con agenti AI di programmazione come Claude Code e Codex. Mette in una finestra terminali, agenti, editor, file explorer, SQL, SSH e un browser di debug, così non devi passare da cinque programmi per seguire ciò che sta facendo un agente. È scritta in Rust e disegna l'interfaccia con Direct2D, senza webview.

<p align="center">
  <img src="site/assets/shots/it/window.webp" alt="La finestra di Spritzer con terminali, colonna Agenti e file explorer" width="900">
</p>

Ogni sezione qui sotto riguarda un'area dell'app e termina con i link alle pagine corrispondenti delle [guide del sito](https://giovanni1926.github.io/spritzer/it/guide/), che la spiegano passo per passo.

## Terminali e agenti

Ogni terminale è un pane con una ConPTY locale e un emulatore VT (libghostty). I pane si dividono e si dispongono come in tmux, con `Ctrl+B` come prefisso.

<p align="center"><img src="site/assets/shots/it/agents.webp" alt="Terminali e agenti in pane divisi" width="800"></p>

- Shell PowerShell, Git Bash e WSL, più Claude Code, Codex, opencode, GitHub Copilot CLI e Antigravity, dal pulsante `+` o dal launcher (`Ctrl+B Spazio`).
- Split verticali e orizzontali, ridimensionamento, zoom, scambio e intestazioni dei pane rinominabili.
- Tab e workspace con layout salvati, e terminali che si possono mandare in background.
- Selezione e copia, e `Ctrl+click` sui percorsi e sui link che la shell stampa.
- File trascinati sul terminale.

Guide: [terminali](https://giovanni1926.github.io/spritzer/it/guide/terminals.html), [workspace e tab](https://giovanni1926.github.io/spritzer/it/guide/workspace.html), [integrazione con Claude Code e Codex](https://giovanni1926.github.io/spritzer/it/guide/agents-integration.html).

## Conversazioni con gli agenti

Una conversazione è una chat con un agente dentro un pane, al posto del terminale (Ctrl+B g, "Nuova conversazione" nel menu `▾` o dal launcher). Ogni agente usa il proprio accesso e i propri limiti: Spritzer non unifica gli abbonamenti.

<p align="center"><img src="site/assets/shots/it/chat-new.webp" alt="La schermata Nuova conversazione con gli agenti, il modello iniziale e gli agenti del progetto" width="800"></p>

- Agenti Claude Code, Codex, GitHub Copilot CLI, opencode e Antigravity, con modello, ragionamento e permessi che si cambiano anche a metà conversazione.
- Comandi e skill con `/`, file del workspace con `@`, immagini allegate, messaggi in coda e ricerca nella chat.
- SmallMonk, il monaco sotto il campo: ripulisce il materiale incollato, segnala nella prosa richieste in contrasto e riferimenti poco chiari, segna gli errori di ortografia e stima il costo, con limiti per messaggio e per sessione. L'analisi della prosa manda il testo al fornitore dell'agente scelto nelle impostazioni.
- Schede di permesso, domande e piani sopra il campo, con `1`, `2`, `3` ed `Esc`; «Consenti sempre» vale solo per quella conversazione e «Consenti tutto» salta i permessi successivi della conversazione.
- Agenti del progetto in `.spritzer/agents.json` (nome, motore, modello, ragionamento e obiettivo), con fiducia, interruttori e deleghe anche in parallelo: scheda con i passi, pane del delegato, righe in colonna Agenti, elenco degli agenti richiamati, permessi riportati nella chat e avviso se lo stesso file cambia in due posti.
- "Apri nel terminale" riprende la stessa sessione e "Torna alla conversazione" riporta indietro; la conversazione si riprende anche da Sessioni.
- I messaggi stanno solo sul computer, in `%LOCALAPPDATA%\spritzer\chats`, e restano 30 giorni dalla chiusura del pane; le bozze non inviate in `chat-drafts.json`.

Guida: [conversazioni con gli agenti](https://giovanni1926.github.io/spritzer/it/guide/conversations.html).

## Colonna Agenti e consumo

Spritzer legge cosa sta facendo ogni agente e lo mostra accanto ai terminali, e legge i file locali degli agenti per mostrare quanto dei loro limiti hai usato.

<p align="center"><img src="site/assets/shots/it/agents-column.webp" alt="La colonna Agenti con agenti e subagent" width="800"></p>

- Lo stato di ogni agente (al lavoro, in attesa di input, finito, bloccato) come barretta colorata in cima al pane, pallino ed etichetta nell'intestazione e pallino nella tab, e la taskbar che lampeggia quando uno aspetta te.
- Suoni per agente finito e in attesa, che si possono limitare a quando la finestra non ha il focus.
- Una colonna con gli agenti dei terminali e delle conversazioni e, sotto ognuno, i suoi subagent e le deleghe, con una vista di dettaglio.
- Un elenco Sessioni per riprendere (anche in conversazione, per Claude Code), fare fork, rinominare e raggruppare le sessioni passate di Claude Code, Codex, opencode e GitHub Copilot CLI.
- Un pannello consumo (`Ctrl+B u`) con i limiti delle 5 ore e settimanali di Claude Code e il consumo di Codex, opencode e Copilot CLI, una barra del consumo per il pane selezionato e la ripartizione del contesto.

<p align="center"><img src="site/assets/shots/it/usage.webp" alt="Il pannello consumo" width="800"></p>

Guide: [agenti e colonna Agenti](https://giovanni1926.github.io/spritzer/it/guide/agents.html), [pannello consumo](https://giovanni1926.github.io/spritzer/it/guide/usage.html).

## Explorer ed editor

<p align="center"><img src="site/assets/shots/it/explorer-editor.webp" alt="Il file explorer accanto all'editor" width="800"></p>

- Un albero di file che si aggiorna quando agenti o altri programmi cambiano i file, con selezione multipla, trascinamento, copia, taglia e incolla.
- Stato git e worktree nell'explorer.
- Tab dei file, vista divisa e finestre staccate, cerca e sostituisci, formattazione e scelta della codifica.
- Anteprima Markdown, visualizzatore PDF, visualizzatori di immagini e diff.

<p align="center"><img src="site/assets/shots/it/markdown-preview.webp" alt="Un file Markdown in anteprima" width="800"></p>

Guide: [explorer dei file](https://giovanni1926.github.io/spritzer/it/guide/explorer.html), [editor e anteprima Markdown](https://giovanni1926.github.io/spritzer/it/guide/editor.html).

## Ricerca

Ogni workspace ha un indice di file, testo e simboli che si aggiorna da solo. Finché non è pronto le ricerche funzionano lo stesso con una scansione diretta, solo più lenta.

<p align="center"><img src="site/assets/shots/it/find-file.webp" alt="Il popup Cerca file aperto con il doppio Shift" width="800"></p>

- Cerca file per nome, anche approssimato, con il doppio Shift.
- Cerca nei file, anche in quelli non salvati.
- Definizioni e usi con `Ctrl+click`.

Guida: [ricerca nei file](https://giovanni1926.github.io/spritzer/it/guide/search.html).

## SQL e `spritzer-sql`

Query da fogli `.sql` o console momentanee su SQL Server, PostgreSQL, MySQL/MariaDB, Oracle, Snowflake, Databricks, SQLite e ODBC generico.

<p align="center"><img src="site/assets/shots/it/sql.webp" alt="Un foglio SQL con i risultati" width="800"></p>

- Connessioni salvate con pulsante di prova; le password stanno nella Gestione credenziali di Windows e mai in `config.toml`.
- Connessioni in sola lettura e colorate, che chiedono conferma prima delle istruzioni che modificano i dati.
- Un explorer del database e un pannello dei risultati.
- `spritzer-sql`, un comando da lanciare in PowerShell per una connessione, e un server MCP con cui gli agenti possono interrogarla. Le modifiche da CLI e MCP restano disattivate finché non le consenti per ogni connessione.

Guida: [collegare un database](https://giovanni1926.github.io/spritzer/it/guide/database.html).

## Richieste API

Scrivi chiamate REST e SOAP come file `.http` del progetto, nel formato dei client REST di VS Code e JetBrains.

<p align="center"><img src="site/assets/shots/it/api.webp" alt="Una richiesta .http con la risposta" width="800"></p>

- Una vista a modulo e una vista sorgente dello stesso file, con variabili, ambienti da `http-client.env.json` e autenticazione Basic e Bearer.
- SOAP 1.1 e 1.2 con importazione del WSDL.
- Stato, tempo, dimensione e corpo formattato per la risposta.

Guida: [richieste API](https://giovanni1926.github.io/spritzer/it/guide/api.html).

## SSH

<p align="center"><img src="site/assets/shots/it/ssh.webp" alt="Connessioni SSH salvate" width="800"></p>

- Connessioni salvate che si aprono come terminali con l'`ssh` di OpenSSH per Windows, con file di chiave, `ProxyJump` e opzioni `-o`.
- Gli host di `~/.ssh/config` possono comparire come connessioni.
- I file trascinati su un pane SSH vengono caricati.
- Password e passphrase non si salvano mai.

Guida: [connessioni SSH](https://giovanni1926.github.io/spritzer/it/guide/ssh.html).

## Browser di debug via MCP

Un pannello WebView2 (il motore di Edge) accanto ai terminali, per provare le interfacce web locali. Gli agenti possono pilotarlo via MCP.

<p align="center"><img src="site/assets/shots/it/browser.webp" alt="Il browser di debug accanto a un terminale" width="800"></p>

- Si apre con `Ctrl+click` su un link `localhost` nel terminale.
- Errori di console e di rete, che puoi inoltrare all'agente della shell attiva.
- Annotazioni sugli elementi della pagina, con selettore, testo vicino, stili e screenshot, passate a un agente come Markdown.

Guida: [browser di debug](https://giovanni1926.github.io/spritzer/it/guide/browser.html).

## Sandbox Linux

Un Linux in WebAssembly dentro un pane, senza WSL. La sua rete passa da un server Wisp locale su 127.0.0.1.

<p align="center"><img src="site/assets/shots/it/sandbox.webp" alt="La sandbox Linux in un pane" width="800"></p>

Guida: [la sandbox Linux](https://giovanni1926.github.io/spritzer/it/guide/sandbox.html).

## Variabili `$env` per gli agenti

Imposta variabili come `ANTHROPIC_MODEL` in modo che le ricevano solo gli agenti e non le tue shell, con profili e segreti.

<p align="center"><img src="site/assets/shots/it/env.webp" alt="Profili di variabili d'ambiente per gli agenti" width="800"></p>

Guida: [variabili per gli agenti](https://giovanni1926.github.io/spritzer/it/guide/env-variables.html).

## Impostazioni e primo avvio

<p align="center"><img src="site/assets/shots/it/settings.webp" alt="Il pannello delle impostazioni" width="800"></p>

- Impostazioni (`Ctrl+,`) per tema, lingua, grandezze, integrazioni con Claude Code e Codex e scorciatoie.
- Conversazioni con gli agenti (`Ctrl+B g`), agenti del progetto e delega, oltre ai terminali.
- Un riquadro di primo avvio per aprire una cartella o avviare Claude Code o Codex, e suggerimenti la prima volta che incontri una funzione.
- Un foglio delle scorciatoie su `F1`.

<p align="center"><img src="site/assets/shots/it/first-run.webp" alt="La schermata di primo avvio" width="800"></p>

<p align="center"><img src="site/assets/shots/it/shortcuts.webp" alt="Il foglio delle scorciatoie" width="800"></p>

Guide: [aspetto e impostazioni](https://giovanni1926.github.io/spritzer/it/guide/appearance.html), [scorciatoie](https://giovanni1926.github.io/spritzer/it/guide/shortcuts.html), [primi passi](https://giovanni1926.github.io/spritzer/it/guide/getting-started.html).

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
& ([scriptblock]::Create((irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1))) -Version 0.2.4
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

La [guida all'installazione](https://giovanni1926.github.io/spritzer/it/guide/installation.html) spiega anche gli aggiornamenti e dove finiscono impostazioni e dati.

## Primi passi

1. Avvia Spritzer e premi «Apri una cartella», oppure «Avvia Claude Code» o «Avvia Codex», nel riquadro del primo avvio.
2. Dividi il pane con `Ctrl+B` poi `%` o `"`. `Ctrl+B Spazio` apre il launcher con shell, agenti, connessioni SSH e sandbox Linux.
3. Guarda la colonna Agenti e la barra del consumo mentre l'agente lavora, e premi `Ctrl+B u` per il pannello consumo completo.
4. `F1` apre il foglio delle scorciatoie, `Ctrl+,` le impostazioni.

La [guida ai primi passi](https://giovanni1926.github.io/spritzer/it/guide/getting-started.html) ripercorre gli stessi passi con più dettaglio.

## Privacy

Spritzer non raccoglie telemetria e non contatta server propri. Le connessioni di rete partono
solo da tue azioni: le pagine che apri nel browser di debug, le immagini remote di un'anteprima
Markdown, la rete della Linux sandbox (tramite un server Wisp locale su 127.0.0.1), le
connessioni SSH che avvii e gli agenti (Claude Code, Codex, opencode, GitHub Copilot CLI,
Antigravity) che lanci nei terminali o nelle conversazioni, ciascuno con il proprio accesso e le
proprie condizioni. Il pannello dei consumi legge solo file locali degli agenti. Impostazioni e
dati restano sul tuo PC, in `%APPDATA%\spritzer` e `%LOCALAPPDATA%\spritzer`; i messaggi delle
conversazioni stanno in `%LOCALAPPDATA%\spritzer\chats`.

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

## Documentazione

Se usi l'app, parti dalle [guide del sito](https://giovanni1926.github.io/spritzer/it/guide/), una pagina per area.

Se contribuisci, questi documenti sono in italiano:

- [Issue con label `feature`](https://github.com/Giovanni1926/spritzer/issues?q=label%3Afeature): feature da fare e fatte, come albero di sub-issue. [features/FEATURES.md](features/FEATURES.md) e [features/IMPLEMENTED-FEATURES.md](features/IMPLEMENTED-FEATURES.md) sono l'archivio di prima della migrazione su GitHub.
- [docs/kb/](docs/kb/README.md): cosa fa Spritzer, area per area (knowledge base funzionale).
- [docs/ARCHITETTURA.md](docs/ARCHITETTURA.md): struttura del progetto, livelli Entity-Boundary-Control, scelte architetturali e tecnologiche, piano, stato e storico delle decisioni.
- [docs/studi/](docs/studi/): studi e approfondimenti.
