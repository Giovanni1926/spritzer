# Browser di debug

Pannello WebView2 (il motore di Edge) dentro la finestra di Spritzer, per provare le interfacce
web locali e farle controllare agli agenti.

## Pannello

- Si apre con `Ctrl`+click su un link `localhost`/`127.0.0.1` nel terminale, o quando un agente
  lo usa via MCP. Smistamento dei link nelle impostazioni: auto, sempre interno, sempre di
  sistema.
- Terminali a sinistra, browser a destra, divisore trascinabile (larghezza salvata come
  `browser_width`), ✕ per chiudere. Con il browser aperto resta nella pagina solo il terminale
  col focus; gli altri diventano tab, e un click ne mette uno accanto al browser.
- Il ✕ (e la chiusura della finestra del browser) chiude davvero il browser e libera la memoria:
  i processi `msedgewebview2` escono entro circa un secondo e la finestra DevTools si chiude con
  loro. Si perdono la pagina aperta, la cronologia avanti/indietro, lo stato della pagina e la
  modalità annotazione; restano le note e gli errori di console e rete (`Ctrl+B E`), mentre
  cookie e login restano nel profilo su disco. Un `Ctrl`+click su un link o un comando MCP
  riaprono il browser anche subito dopo. Ridotto a icona, coperto o in un altro workspace il
  browser non si chiude: la pagina si ferma soltanto.
- Barra: indietro/avanti, ricarica/stop, indirizzo, annota, DevTools (anche `F12`), errori; linea
  di caricamento. Indirizzo: `Ctrl+L`/`Alt+D`, tutto selezionato al click, Esc ripristina; senza
  schema si usa `http://` per gli indirizzi locali e `https://` per il resto; `0.0.0.0` e `[::]`
  diventano `localhost`.
- La barra segue il tema dell'app; la pagina no (sfondo bianco come in un browser normale).
- Se il server non risponde compare una pagina d'errore nel tema, con nuovo tentativo ogni 2 s.
- Aprire una pagina non toglie la tastiera al terminale; un click su Spritzer la riprende dalla
  pagina.
- Menu, launcher, impostazioni e pannelli dell'app restano sopra il browser.

## Errori

Errori di console e di rete della pagina (esclusi i 404 di `favicon.ico`): pannello errori nella
barra del browser e pannello `Ctrl+B E` in Spritzer; Invio li inoltra all'agente della shell
attiva. Nel pannello `Ctrl+B E`, `Ctrl+C` copia gli errori negli appunti con l'indirizzo della pagina.

## Annotazioni

Note sugli elementi della pagina da passare a un agente, iniettate da Spritzer: funzionano su
qualsiasi sito senza installare nulla nel progetto.

- Modalità annotazione dal pulsante della barra (Esc per uscire): evidenzia l'elemento sotto il
  puntatore con una descrizione leggibile (ruolo e nome accessibile, stato, zona della pagina).
- Selezione di un elemento, di un testo, di più elementi o di un'area; pausa di animazioni e
  video.
- Ogni nota ha testo, tipo (fix, modifica, domanda) e gravità (bloccante, importante,
  suggerimento), con un segnaposto numerato sulla pagina; si modifica e si cancella.
- Per ogni nota si raccolgono URL, selettore CSS cercabile con grep, testo vicino, posizione,
  stili principali, componenti React e file sorgente in sviluppo, e uno screenshot
  dell'elemento o dell'area. Funziona anche in iframe dello stesso dominio e shadow DOM aperti.
- Barra e pannello delle note flottanti e trascinabili (posizione ricordata). Il pannello mostra
  l'anteprima esatta del testo Markdown per l'agente, con quattro livelli di dettaglio (compatto,
  standard, dettagliato, completo), e la destinazione (il pane attivo, col suo nome).
  Barra, pannello e testo per l'agente seguono la lingua dell'interfaccia (italiano o inglese).
- «Copia negli appunti» e «Invia all'agente» (incolla nel pane senza premere Invio; anche
  `Ctrl+B N`). Il testo riporta l'id di ogni nota.
- L'agente segna una nota risolta con una spiegazione: la nota sparisce dalla pagina, compare un
  avviso e finisce nella sezione «Risolte»; le note risolte non si inviano più.
- Le note restano per pagina finché non si cancellano.

## Server MCP

`spritzer mcp` (stdio) permette a un agente di comandare il browser: apri e naviga, indietro,
ricarica, istantanea della pagina con riferimenti agli elementi, click, scrittura, tasti,
screenshot, JavaScript, attesa di testo o elementi, errori di console e rete, lettura e
risoluzione delle note. Mouse e tastiera sono input reali (DevTools Protocol).

- Si collega all'app aperta, o la avvia.
- Con il browser chiuso, gli strumenti che lavorano sulla pagina lo riaprono sull'ultimo
  indirizzo visitato nella sessione dell'app (o su `about:blank` se non ce n'è uno), aspettano il
  caricamento e poi eseguono. Le pagine d'errore interne non sostituiscono l'ultimo indirizzo;
  un'apertura con URL o un link `Ctrl`+click vanno direttamente all'URL richiesto.
- `spritzer mcp install` registra il server per Claude Code, Codex, opencode e GitHub Copilot
  CLI; la checklist delle impostazioni mostra la riga del server MCP ma non ha un pulsante, e le
  sessioni degli agenti già avviate continuano a non vedere gli strumenti finché non se ne apre
  una nuova.
- Fra gli strumenti c'è `terminal_tail(pane, righe)`: legge le ultime righe dell'output
  dell'ultimo comando finito in un terminale di Spritzer (predefinite 80, al massimo 2000).
  Serve a leggere il contenuto dei comandi riassunti nel contesto dei prompt dell'agente
  ([agenti.md](agenti.md#contesto-dei-prompt-comandi-dei-terminali)): senza il server MCP
  registrato l'agente riceve lo stesso il riassunto dagli hook, ma non ha `terminal_tail`.
