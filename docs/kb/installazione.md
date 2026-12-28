# Installazione, aggiornamenti e dati

## Installazione

```powershell
irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1 | iex
```

- Senza diritti di amministratore, in PowerShell 5.1 o 7. Controlla la build di Windows, ARM64 e
  WebView2, stampa l'avviso di licenza, scarica lo zip e ne verifica lo SHA-256.
- Installa in `%LOCALAPPDATA%\Programs\spritzer`, aggiunge la cartella al PATH dell'utente (servono
  i comandi `spritzer hook`, `statusline` e `mcp`), crea il collegamento nel menu Start e la voce in
  «App installate». Collegamento, icona fissata alla barra delle applicazioni e finestra hanno la
  stessa identità (`GiovanniBalzano.Spritzer`) e l'installer avvisa Windows che l'icona è cambiata,
  così dopo un aggiornamento la barra mostra quella nuova. Sostituisce solo i file del programma:
  impostazioni, layout e dati in `%APPDATA%\spritzer` e `%LOCALAPPDATA%\spritzer` (indici `.spx`
  compresi) restano.
- Requisiti: Windows 10 1809 o successivo, x64 (ARM64 in emulazione); WebView2 per il browser di
  debug e la Linux sandbox. Eseguibile non firmato.
- Disinstallazione da «App installate» o con `uninstall.ps1`; senza opzioni tiene impostazioni e
  dati, mentre `-Purge` è la cancellazione completa esplicita di `%APPDATA%\spritzer` e
  `%LOCALAPPDATA%\spritzer` (indici compresi).
- Licenza Apache-2.0, niente telemetria.

## Aggiornamenti

- Controllo in background all'avvio e ogni 24 ore sull'ultima release GitHub; si spegne con
  «Controlla aggiornamenti» (`update_check`).
- Con una versione nuova compare «⬆ x.y.z» nella barra di stato. Il click, dopo conferma, chiude
  Spritzer, esegue l'installer della versione nuova e lo riapre. Come l'installazione,
  l'aggiornamento sostituisce solo i file del programma e non cancella impostazioni, layout, dati
  né gli indici `.spx`/`.spx.part` in `%LOCALAPPDATA%\spritzer\index`, e non esegue mai
  `uninstall.ps1 -Purge`.
- Se una versione nuova cambia in modo incompatibile il formato degli indici `.spx`, al primo
  avvio Spritzer rimuove solo quei file di indice della versione vecchia e li ricostruisce; gli
  altri dati dell'utente restano.

## Comandi

- `spritzer [-w … -t …]`: avvio da riga di comando (vedi [workspace.md](workspace.md)).
- `spritzer hook`, `spritzer statusline`: usati da Claude Code per stato e limiti.
- `spritzer mcp`, `spritzer mcp install`: server MCP del browser (vedi [browser.md](browser.md)).

## File e cartelle

| Percorso | Contenuto |
|---|---|
| `%APPDATA%\spritzer\config.toml` | impostazioni, tasti, template, connessioni SSH e SQL, variabili `$env` (segreti cifrati) |
| `%APPDATA%\spritzer\layout.json` | workspace, tab, pane, impostazioni dei workspace |
| `%APPDATA%\spritzer\sessions.json` | nomi e gruppi delle sessioni degli agenti |
| `%APPDATA%\spritzer\sql-files.json` | connessione scelta per ogni foglio `.sql` |
| `%LOCALAPPDATA%\spritzer\index\` | indici di ricerca dei workspace |
| `%LOCALAPPDATA%\spritzer\chats\` | messaggi delle conversazioni con gli agenti |
| `%LOCALAPPDATA%\spritzer\sql-trace.log` | traccia delle connessioni SQL |
| `%LOCALAPPDATA%\spritzer\mcp.json` | porta e token del ponte MCP |
| `%LOCALAPPDATA%\spritzer\WebView2\` | dati del browser di debug |
| `%LOCALAPPDATA%\spritzer\captures\` | immagini allegate alle conversazioni |
| `%LOCALAPPDATA%\spritzer\prompt-drafts\`, `prompt-snippets\`, `prompt-history.json` | bozze, libreria e storico della vecchia finestra Prompt Cleaner: non si leggono più, ma non si cancellano |
| Gestione credenziali di Windows | password delle connessioni SQL |
