# Installazione, aggiornamenti e dati

## Installazione

```powershell
irm https://github.com/Giovanni1926/spritzer/releases/latest/download/install.ps1 | iex
```

- Senza diritti di amministratore, in PowerShell 5.1 o 7. Controlla la build di Windows, ARM64 e
  WebView2, stampa l'avviso di licenza, scarica lo zip e ne verifica lo SHA-256.
- Installa in `%LOCALAPPDATA%\Programs\spritzer`, aggiunge la cartella al PATH dell'utente
  (servono i comandi `spritzer hook`, `statusline` e `mcp`), crea il collegamento nel menu Start
  e la voce in «App installate».
- Requisiti: Windows 10 1809 o successivo, x64 (ARM64 in emulazione); WebView2 per il browser di
  debug e la Linux sandbox. Eseguibile non firmato.
- Disinstallazione da «App installate» o con `uninstall.ps1` (`-Purge` cancella anche
  impostazioni e dati).
- Licenza Apache-2.0, niente telemetria.

## Aggiornamenti

- Controllo in background all'avvio e ogni 24 ore sull'ultima release GitHub; si spegne con
  «Controlla aggiornamenti» (`update_check`).
- Con una versione nuova compare «⬆ x.y.z» nella barra di stato. Il click, dopo conferma, chiude
  Spritzer, esegue l'installer della versione nuova e lo riapre.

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
| `%LOCALAPPDATA%\spritzer\sql-trace.log` | traccia delle connessioni SQL |
| `%LOCALAPPDATA%\spritzer\mcp.json` | porta e token del ponte MCP |
| `%LOCALAPPDATA%\spritzer\WebView2\` | dati del browser di debug |
| Gestione credenziali di Windows | password delle connessioni SQL |
