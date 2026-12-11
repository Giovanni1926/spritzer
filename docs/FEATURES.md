# Spritzer — lista feature

`[ ]` da implementare · `[X]` implementata · `(da verificare)` = compilata ma non ancora provata a mano dall'utente.
Regole d'uso in [CLAUDE.md](../CLAUDE.md).

## Terminali e pane
- [X] Finestra nativa con un terminale `hc` attaccato (I/O, colori, cursore, resize, DPI)
- [X] Split stile tmux verticale/orizzontale, nuovo pane nella cartella del pane attivo (da verificare)
- [X] Focus con frecce, resize con Alt/Ctrl+frecce, zoom, swap, chiusura pane (da verificare)
- [X] Click su un pane per dargli il focus (da verificare)
- [X] Scorrimento con rotella e `Shift+PgSu/PgGiù`, mouse SGR/X10 nei programmi a schermo intero (da verificare)
- [X] Incolla con `Ctrl+Shift+V`, bracketed paste (da verificare)
- [X] Tasti speciali codificati con l'encoder di libghostty
- [X] Risposte automatiche del terminale (DA, XTVERSION…)
- [ ] Selezione e copia (`Ctrl+Shift+C`)
- [ ] Copy mode
- [ ] IME
- [ ] Trascinamento dei divisori tra pane
- [X] Menu contestuale (tasto destro) sull'intestazione della shell con le operazioni tmux (da verificare)
  - [X] Split verticale / orizzontale (da verificare)
  - [X] Zoom, scambia, chiudi pane (da verificare)
  - [X] Rinomina (vedi sotto) (da verificare)
- [X] Intestazione della shell con il nome di quello che sta facendo (titolo/processo in primo piano) (da verificare)
- [X] Rinomina dell'intestazione della shell (il nome scelto resta finché non lo si azzera, e viene salvato) (da verificare)
- [X] Cursore del mouse coerente con l'area sotto il puntatore (I-beam sul testo, mano su tab e pulsanti, frecce di ridimensionamento sui divisori) (da verificare)
- [X] Nuova shell avviabile direttamente con Claude Code o Codex, oltre a PowerShell (da verificare)
- [ ] Controllo all'avvio di quali CLI degli agenti sono installate (Claude Code, Codex, ecc.): nei menu si propongono solo quelle trovate, le altre appaiono disattivate con l'indicazione "non installato"
- [ ] Shell WSL tra i programmi avviabili (se WSL è presente)
  - [ ] Scelta della distribuzione tra quelle installate (Ubuntu, Debian, ecc.)
- [ ] Icona accanto a ogni voce nella scelta di agente o shell (PowerShell, Claude Code, Codex, WSL e le singole distribuzioni)

## Tab, workspace e persistenza
- [X] Tab: nuova, successiva/precedente, `1-9`, chiusura, click sulla barra, pulsante `+` (da verificare)
- [X] Salvataggio di tab, layout e pane nel documento `spritzer` di `hc`
- [X] Riapertura con riattacco ai terminali esistenti e 2000 righe di storico
- [X] Workspace: gruppo di shell che condividono la stessa cartella (da verificare)
  - [X] Il `+` apre una nuova shell nella cartella del workspace attivo (da verificare)
  - [X] Sidebar divisa: workspace in alto, agenti in basso (da verificare)
  - [X] Salvataggio e ripristino dei workspace nel documento `spritzer` di `hc` (da verificare)
- [X] Menu accanto al `+` per aprire una shell in una cartella scelta con la finestra di selezione cartelle di Windows (da verificare)
  - [X] Scelta del programma da avviare: PowerShell, Claude Code, Codex (da verificare)

## Agenti
- [X] Sidebar "Terminali e agenti" (da verificare)
- [X] Stato agente e cartella corrente da eventi `hc` (da verificare)
- [X] Bordo pane e pallino tab colorati per stato (da verificare)
- [X] Flash della taskbar quando un agente attende input (da verificare)
- [X] Suoni configurabili per agente finito / in attesa (da verificare)
- [X] Suoni rilassanti integrati nell'app (goccia d'acqua, campanella morbida, ecc.) al posto dei suoni di sistema di Windows (da verificare)
  - [X] Scelta del suono nelle impostazioni, con ascolto di prova (da verificare)
- [ ] Launcher dei template agenti (`Ctrl+B Spazio`)
- [ ] ~~Macchine remote via SSH~~ (scartata: dipendeva da `hc`, rimosso)

## Usage
- [ ] Pannello usage Claude Code: limiti 5h/settimanali e costi (bridge statusLine + transcript)
- [ ] Pannello usage Codex (rollout JSONL)
- [X] Barra in basso con il consumo dell'agente nella shell selezionata (Claude Code o Codex) (da verificare)
  - [X] Cambia contenuto quando cambia la shell selezionata; nascosta o vuota se la shell non esegue un agente (da verificare)
  - [X] Opzione nelle impostazioni per mostrarla o nasconderla (da verificare)
- [X] Budget utilizzato rispetto al piano dell'utente (da verificare)
  - [X] Piano Claude scelto nelle impostazioni (Pro, Max 5x, Max 20x, API) e piano Codex (Plus, Pro, API) (da verificare)
  - [X] Percentuale di budget usata e tempo al reset (limiti 5h e settimanali), adattata al piano (da verificare)
  - [X] Bridge statusLine di Claude Code per leggere i limiti reali (attivazione esplicita dalle impostazioni) (da verificare)
- [X] Ripartizione del contesto (stile `/context`): system prompt, tool, MCP, memoria, messaggi, spazio libero (da verificare)

## File explorer
- [X] Pannello con l'albero della cartella in cui lavora la shell attiva (da verificare)
  - [X] Albero di cartelle e file espandibile, aggiornato quando cambia la shell attiva o la sua cartella (da verificare)
  - [X] Apertura di un file con un click (da verificare)
- [X] Editor dei file aperti dall'albero (RichEdit, sostituito dall'editor nuovo): modifica e salvataggio (da verificare)
- [X] Anteprima dei file Markdown renderizzati (da verificare)
- [X] Editor nuovo, più bello, al posto del RichEdit (scelto dopo ricerca di soluzioni native Windows) (da verificare)
  - [X] Evidenziazione della sintassi in base al tipo di file (da verificare)
  - [X] Editor e anteprima Markdown nel pannello laterale accanto all'explorer, senza coprire i terminali (da verificare)
- [X] Integrazione git nell'explorer (da verificare)
  - [X] Branch corrente della cartella mostrato nel pannello (da verificare)
  - [X] File modificati, aggiunti, eliminati o non tracciati evidenziati nell'albero (da verificare)
  - [X] Elenco dei file toccati (stile `git status`) oltre all'albero (da verificare)
- [X] Worktree git (da verificare)
  - [X] Nuovo workspace in un nuovo worktree (nuovo branch) dal menu `▾` (da verificare)
  - [X] Workspace che mostrano branch e worktree nella sidebar (da verificare)
  - [X] Rimozione del worktree alla chiusura del workspace, con conferma (da verificare)

## Aspetto e impostazioni
- [X] Pannello impostazioni (`Ctrl+,`, `Ctrl+B ,`, ingranaggio) (da verificare)
- [X] 8 temi, barra del titolo chiara/scura automatica (da verificare)
- [X] Scelta del font monospazio e dimensione con `Ctrl+=`/`Ctrl+-`/`Ctrl+0` (da verificare)
- [X] Icona: bicchiere di spritz con `>_`
- [X] Colonna dei workspace comprimibile ed espandibile (da verificare)
- [X] Menu a comparsa che rispettano il tema dell'app (da verificare)
- [ ] Keymap configurabile da TOML

## Tecnico
- [ ] Modalità senza `hc`: terminali avviati direttamente con ConPTY, output interpretato da libghostty
  - [X] Backend PTY locale (ConPTY: `CreatePseudoConsole`, pipe, resize, uscita del processo) (da verificare)
  - [X] Avvio di PowerShell / Claude Code / Codex senza `hc` (da verificare)
  - [X] Layout e impostazioni in un file JSON locale (`%APPDATA%\spritzer\layout.json`) invece di `doc.get`/`doc.set` (da verificare)
  - [X] Stato agenti (OSC 7501) e cartella corrente (OSC 7, OSC 9;9) letti dallo stream del terminale (da verificare)
  - [ ] Stato "blocked" di Claude Code senza OSC 7501 (oggi non riconosciuto: niente suono/flash "attende input")
- [ ] ~~Chiamate `hc` asincrone~~ (scartata: `hc` rimosso)
- [ ] Misura RAM build release con 1 e 8 pane (obiettivo < 35 MB)
