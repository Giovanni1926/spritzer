# Knowledge base funzionale di Spritzer

Cosa fa Spritzer oggi, visto da chi lo usa: funzioni, comandi, tasti, menu e dove finiscono i
dati. Non spiega il codice (struttura, livelli e scelte tecniche sono in
[ARCHITETTURA.md](../ARCHITETTURA.md)) e non tiene lo stato delle feature (Todo, In progress, In
review, Done: stato nativo delle issue GitHub).

Ultimo aggiornamento: 2026-12-28

## Aree

| File | Cosa copre |
|---|---|
| [terminali.md](terminali.md) | pane stile tmux, programmi avviabili, selezione e copia, mouse, IME, link, file trascinati, Linux sandbox |
| [workspace.md](workspace.md) | workspace, tab dei terminali, terminali in background, persistenza, impostazioni del workspace, avvio da riga di comando |
| [onboarding.md](onboarding.md) | schermata di primo avvio, foglio delle scorciatoie, avvio fallito di un agente, sito web |
| [agenti.md](agenti.md) | stato degli agenti, colonna AGENTI, subagent, notifiche, launcher, sessioni, variabili d'ambiente `$env` |
| [conversazioni.md](conversazioni.md) | conversazioni con gli agenti in un pane: apertura, stato, messaggi, campo per scrivere, chiusura |
| [finestra-prompt.md](finestra-prompt.md) | Prompt Cleaner: destinazione, «Prima» e «Dopo», note del lint e checklist, analisi della prosa, riferimenti e materiale incollato, file `.prompt.md` e bozze, libreria e variabili, allegati e screenshot di una regione, invio, coda, più destinazioni e confronto fra destinazioni, budget, costo e statistiche, impostazioni e scorciatoie |
| [consumo.md](consumo.md) | pannello consumo, barra del consumo, piani e limiti, ripartizione del contesto |
| [explorer.md](explorer.md) | albero dei file, operazioni sui file, trascinamento, appunti, git e worktree |
| [editor.md](editor.md) | editor, tab dei file, vista divisa, finestre staccate, codifiche, formattazione, anteprima Markdown, immagini, PDF, diff |
| [ricerca.md](ricerca.md) | indice del workspace, Cerca file (doppio Shift), Cerca nei file, `Ctrl+click` su definizioni e usage, `Ctrl+F` |
| [sql.md](sql.md) | connessioni, driver, fogli `.sql`, risultati, explorer del database, sessioni del server, CLI |
| [api.md](api.md) | richieste REST e SOAP in file `.http`, console momentanee, menu Strumenti |
| [ssh.md](ssh.md) | connessioni SSH, caricamento dei file nelle sessioni, importa ed esporta connessioni |
| [browser.md](browser.md) | browser di debug, annotazioni sulla pagina, errori, server MCP |
| [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md) | pannello impostazioni, temi, lingue, grandezze, popup e modali, tooltip, tasti |
| [installazione.md](installazione.md) | installazione, disinstallazione, aggiornamenti, file e cartelle dei dati |

## Come si aggiorna

- Ogni feature implementata aggiorna il file della sua area (la skill `implements-features` lo
  fa insieme a `ARCHITETTURA.md`). Se nessuna area va bene, se ne crea una nuova e la si
  aggiunge alla tabella qui sopra.
- Si descrive il comportamento attuale, non la storia: una funzione cambiata si riscrive, una
  tolta si cancella. Date, branch e motivi delle scelte vanno in `ARCHITETTURA.md`.
- Per ogni funzione: cosa fa, come la si raggiunge (tasto, menu, pulsante), i limiti che l'utente
  nota e, se salva qualcosa, dove (`config.toml`, `layout.json`…).
- Niente dettagli di implementazione (moduli, tipi, crate), salvo i nomi di file e chiavi che
  l'utente vede o modifica.
- Aggiorna la data in cima a questo file.
