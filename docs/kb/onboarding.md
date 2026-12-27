# Primo avvio e aiuti

## Schermata di primo avvio

Quando non esiste nessun workspace (al primo avvio, o chiudendo tutti i workspace), al centro
della finestra compare un riquadro con il nome Spritzer in grassetto leggero, una riga su cosa fa
e i pulsanti (arrotondati con bordo, come quelli dei pannelli; il fuoco si vede come un anello
colorato):

- «Apri una cartella»: apre la scelta della cartella di Windows, poi il launcher già impostato su
  quella cartella; Esc nella scelta non fa nulla (Esc nel launcher lascia il workspace vuoto);
- «Avvia Claude Code», «Avvia Codex» e «Avvia Antigravity»: compaiono solo se il comando
  (`claude_command`, `codex_command`, `antigravity_command`) si trova nel PATH o nelle cartelle d'installazione note, e partono nella
  cartella dell'utente; i comandi si rilevano all'avvio, quindi un cambio vale dal riavvio;
- «Apri un terminale»: avvia la shell predefinita nella cartella dell'utente.

Da tastiera: frecce o Tab spostano il fuoco sui pulsanti (Maiusc+Tab indietro), Invio o Spazio
attivano quello a fuoco, Esc toglie il fuoco.

Sotto il titolo in maiuscolo piccolo SCORCIATOIE ESSENZIALI ci sono quattro scorciatoie (avvia un programma o un agente, dividi il pannello,
cerca nel terminale, tutte le scorciatoie) con i tasti attivi in `config.toml`: se cambi un tasto
cambia la riga, se lo togli la riga sparisce. «Tutte le scorciatoie» è un link che apre il foglio
delle scorciatoie. Il riquadro sparisce appena si apre qualcosa; con
la finestra stretta le scorciatoie si nascondono prima dei pulsanti, che vanno a capo e infine in
colonna. I workspace creati si salvano in `%APPDATA%\spritzer\layout.json` come gli altri.

## Suggerimenti alla prima occasione

Alla prima occasione compare un piccolo riquadro con una freccia che punta al punto giusto
dell'interfaccia. Ce n'è uno solo alla volta e ognuno compare una volta sola:

- primo agente avviato: punta alla colonna AGENTI;
- primo agente che attende input: punta alla riga dell'agente e parla di suono e notifica;
- primo split: punta al divisore, che si trascina per ridimensionare;
- secondo workspace: punta al selettore dei workspace (ogni cartella ha il suo layout);
- primo cambio di `$env` con agenti da riavviare: punta all'intestazione del pane con l'icona ⟳;
- stato di Claude che non arriva: se un pane Claude Code gira da circa 30 secondi senza segnali
  di stato (né la sequenza di stato né gli hook) e la checklist «Integrazioni» ha qualche riga ✕,
  il riquadro «Lo stato di Claude non arriva» punta all'intestazione del pane; un clic sul resto
  del riquadro apre le impostazioni sulla categoria «Integrazioni», mentre un clic sulla sua «✕»
  chiude e basta (Esc lo chiude e basta). Non compare se l'integrazione è a posto (le righe
  facoltative non contano).

Il testo sta su al massimo 3 righe, con una «✕» in alto a destra, che diventa rossa sotto il
mouse; il cursore è a manina sul riquadro e sulla «✕». Un clic sul riquadro o sulla «✕», oppure
Esc, lo chiude e lo segna come visto. Il clic sul riquadro o sulla «✕» funziona sempre, anche
quando sopra ci sono impostazioni, menu, popup o altri pannelli; un clic fuori dal riquadro
invece non lo chiude e arriva al controllo che sta sotto. Segue la finestra quando si sposta; se
il punto a cui indica sparisce (per esempio il pane viene chiuso) si chiude senza segnarlo visto e
può ricomparire. Se nel pane attivo hai scritto negli ultimi 3 secondi il suggerimento aspetta
l'occasione successiva. Il ripristino dei workspace all'avvio non ne fa comparire. Sopra il
browser di debug il riquadro può restare coperto. Si spengono dalle impostazioni (categoria
«Sistema»); quelli già visti sono salvati in `config.toml` (`hints_seen`).

## Foglio delle scorciatoie

`Ctrl+B ?` o `F1`, oppure Strumenti → Scorciatoie, apre un foglio a tutta finestra con le
scorciatoie attive divise in Pane, Tab e workspace, Explorer ed editor, Ricerca, Agenti e
Prompt Cleaner. Le righe seguono i tasti configurati in `config.toml` (`[keys]` e prefisso),
comprese quelle tolte; quelle di Prompt Cleaner hanno sotto una breve descrizione e, se
il tasto è già preso da editor o terminale, il conflitto; il
campo in alto filtra per nome o tasto, `Esc` chiude e rotella, `PgSu`/`PgGiù`, frecce,
`Home`/`Fine` scorrono. Il foglio ha l'aspetto degli altri pannelli: titolo con un filo sotto,
campo di ricerca arrotondato con l'anello del focus, aree in maiuscolo piccolo, piede con i tasti.

`F1` è legato al foglio e quindi non arriva più al terminale né all'editor; togliendolo in
`config.toml` (`"F1" = "none"`) il tasto torna al terminale.

## Avvio di un agente fallito

Se un agente (Claude Code, Codex, opencode, GitHub Copilot, Antigravity) o un programma si chiude subito
perché il comando non esiste (codice 9009 di `cmd` o output «non è riconosciuto» / «is not
recognized»), il messaggio dice quale comando è stato cercato e quale voce correggere in
`config.toml` (`claude_command`, `codex_command`, `opencode_command`, `copilot_command`,
`antigravity_command`), con il
pulsante «Apri config.toml» che apre il file nell'editor (lo crea con i valori correnti se non
esiste). Negli altri casi resta il messaggio «Il programma si è chiuso subito (codice N)»; in
entrambi i casi sotto ci sono le ultime righe dell'output.

## Sito web

Il sito ufficiale è in `site/`, pubblicato con GitHub Pages: in italiano (`it/`) e inglese
(`en/`), con tema chiaro o scuro secondo il sistema, testata con logo e menu (Home, Guide,
Download, GitHub), selettore IT/EN e piè di pagina. La pagina d'ingresso sceglie la lingua del
browser e offre i link manuali.

- **Home**: in cima cosa fa Spritzer e il comando di installazione con il pulsante «Copia»
  (conferma «Comando copiato.»); poi le funzioni principali (terminali e agenti, Agenti e consumi,
  explorer ed editor, ricerca, SQL, browser di debug, sandbox Linux, `$env`), requisiti, privacy,
  licenza e link a release e guide. Gli screenshot stanno in `site/assets/shots/` (italiano e
  inglese) e si rigenerano con `scripts/screenshots.ps1`.
- **Guide**: in `guide/`, con un indice e una pagina per funzione. I percorsi sono stabili e
  uguali nelle due lingue, così il selettore IT/EN resta sulla stessa guida: `getting-started`,
  `shortcuts`, `database`, `env-variables`, `ssh`, `sandbox`, `agents-integration`, `explorer`
  (selezione multipla e operazioni sull'insieme), `editor` (anteprima Markdown e link a file e
  cartelle), `terminals` (percorsi cliccabili). Il vecchio `guide.html` porta all'indice.
- Il sito si aggiorna a ogni push su `main` che tocca `site/` (o a mano dal workflow Actions);
  chi fa un fork deve attivare GitHub Pages (Settings → Pages, sorgente GitHub Actions).

Il `README.md` è in inglese e `README.it.md` in italiano, con un link reciproco in cima.
