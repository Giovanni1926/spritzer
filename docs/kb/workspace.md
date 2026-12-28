# Workspace, tab e persistenza

## Workspace

Un workspace è una cartella di lavoro con i suoi terminali, i file aperti e il suo indice di
ricerca.

- Colonna di sinistra: selettore del workspace attivo in cima (riquadro arrotondato con ▾,
  pallino di stato, nome in grassetto leggero e cartella) sotto il titolo «Workspace», albero dei
  file sotto. Il popup dei workspace (selettore,
  `Ctrl+B w` o «Scegli workspace…» nel menu ▾) mostra per ognuno pallino, nome, cartella, shell e
  branch; frecce, Invio ed Esc. Percorsi e nomi troppo lunghi si accorciano con «…» all'inizio.
- Nuovo workspace: «+» nell'intestazione Workspace o «Nuovo workspace da cartella…»; si crea
  subito dopo la scelta della cartella, senza terminali. Dal menu ▾ anche in un nuovo worktree git
  (vedi [explorer.md](explorer.md#git-e-worktree)).
- Un workspace può restare senza terminali: chiudendo l'ultimo resta vuoto con l'invito ad aprirne
  uno; il foglio SQL o l'editor si prendono allora tutto lo spazio.
- «×» sulla riga chiude il workspace (conferma se un agente al suo interno sta lavorando).
- La colonna si comprime con « e si riapre con »: compressa mostra l'iniziale del workspace
  attivo col suo pallino, e un click apre la scelta. Larghezza regolabile trascinando il bordo
  (160–600 px, mai oltre metà finestra, salvata come `sidebar_width`); doppio click sul bordo la
  adatta al nome più lungo visibile, un altro la riporta a 230. I nomi troncati nell'albero hanno
  un tooltip col nome intero.
- Cambiando workspace: l'albero si sposta sulla nuova cartella, le tab dei file restano al
  workspace che le aveva (quelle fuori dalla cartella del nuovo si chiudono, con
  salva/scarta/annulla se modificate) e tornandoci si riaprono alla stessa posizione.

## Impostazioni del workspace

L'ingranaggio ⚙ sulla riga del workspace (visibile al passaggio e sul workspace attivo) apre
«Impostazioni del workspace». Si salvano in `layout.json`, mai nella cartella del progetto.

- Scheda «Editor»: codifica predefinita dei file del workspace (o «Come le impostazioni
  generali»). Le codifiche scelte per singoli file si ricordano qui (vedi
  [editor.md](editor.md#codifiche)).
- Scheda «Note del prompt»: regole del lint di Prompt Cleaner accese o spente nel workspace.
- Scheda «Limiti di costo»: costo massimo per prompt e per sessione nella moneta dell'agente,
  salvati in `layout.json` (`budget.max_prompt`, `budget.max_session`); vuoto = nessun limite
  (vedi [consumo.md](consumo.md#budget-di-costo-del-prompt)).

## Barra del titolo e tab dei terminali

Come in Windows Terminal, in alto c'è una sola barra, che prende il posto della barra del titolo
di Windows e della vecchia barra delle tab. Da sinistra:

- la riga «Workspace» della colonna di sinistra, con «+» e il pulsante che la comprime: la colonna
  arriva fino in cima. Il titolo della finestra si legge nella barra delle applicazioni e in Alt+Tab;
- le tab dei terminali del workspace attivo, allineate all'inizio dell'area dei pane: pallino di
  stato, segno del terminale, nome dell'intestazione e «×» (sulla tab attiva e su quella sotto il
  mouse). `Ctrl+B c` nuova, `n`/`p` successiva/precedente, `1-9` vai alla tab, `&` chiude;
- «» N» con le tab che non ci stanno (la tab attiva resta sempre visibile), poi «+» (nuovo
  terminale) e la freccia del menu (altri programmi, workspace e worktree);
- a destra i pulsanti `$env`, consumo, esplora file, strumenti e impostazioni (acceso in colore
  d'accento quando il pannello è aperto) e i controlli della finestra: riduci,
  ingrandisci/ripristina, chiudi (rossa sotto il mouse).

Lo spazio vuoto della barra (anche la riga «Workspace» e sopra e sotto le tab) sposta la finestra;
il doppio clic la ingrandisce o la ripristina, il tasto destro apre il menu di sistema.
Passando sul pulsante «ingrandisci» Windows 11 mostra i layout di Snap. Bordi,
angoli e Aero Snap ridimensionano come prima, anche dal bordo in alto; da ingrandita la barra non
esce dallo schermo. Con la finestra non attiva pulsanti e controlli sono attenuati. Con un
menu o un popup aperto, un clic sullo spazio vuoto chiude il popup invece di spostare la finestra.
`Alt+Spazio` apre il menu di sistema. Le finestre staccate dei documenti tengono la barra del
titolo di Windows.
- Le tab dei file (editor) hanno un segno diverso da quelle dei terminali, ma lo stesso aspetto:
  l'attiva è una pillola arrotondata col tono della selezione e un trattino d'accento in basso, la
  tab sotto il mouse si schiarisce, la «×» sotto il mouse ha un riquadro arrotondato. I terminali
  in pagina hanno il testo attenuato, quelli in background ancora più tenue.

## Terminali nella pagina e in background

- I terminali affiancati nella pagina sono al più 8 (da 1 a 12 nelle impostazioni), e uno nuovo
  entra solo se lo split lascia almeno 40 colonne × 8 righe. Oltre il limite il nuovo prende il
  posto di quello col focus, che passa in una tab, con un avviso nella barra di stato.
- «–» nell'intestazione o «Invia in background» (menu dell'intestazione o della tab): il
  terminale lascia la pagina e resta come tab.
- Click su una tab in background: scambia quel terminale con quello attivo. Il menu della tab
  offre «Sostituisci al terminale attivo», «Mostra affiancato», «Invia in background», «Chiudi».
- «Mostra i terminali in background» (menu dell'intestazione) porta in pagina un riquadro con
  piccole tab per passare dall'uno all'altro.
- Chiudendo l'ultimo terminale della pagina entra il primo in tab.

## Persistenza

- Workspace, tab, layout dei pane, nomi delle intestazioni, terminali in background e larghezze
  si salvano in `%APPDATA%\spritzer\layout.json` (scrittura atomica).
- Alla riapertura workspace e layout si ricreano con processi nuovi, senza lo storico dei
  terminali. Un pane che aveva ripreso una sessione di un agente la riprende di nuovo.
- Chiudendo l'app con agenti al lavoro compare una conferma nel tema dell'app con l'elenco degli
  agenti (Annulla è il tasto predefinito).

## Avvio da riga di comando

Come `wt.exe`: `spritzer -w <cartella> -t <programma> …`

- `-w`/`--workspace <cartella>` apre (o riusa) il workspace della cartella e lo rende attivo;
  ogni `-w` inizia un nuovo gruppo.
- `-t`/`--terminal <programma>`, ripetibile: `pwsh`, `cmd`, `claude`, `codex`, `opencode`,
  `copilot`, `agy` (o `antigravity`), `wsl[:distro]`, `ssh:<connessione>` o una riga di comando tra virgolette; senza `-w`
  vale la cartella corrente.
- Opzioni del terminale appena indicato: `-d`/`--dir <cartella>`, `--title <nome>`, `--bg` (in
  background).
- `-h`/`--help` e `--version` stampano su stdout; gli errori di sintassi danno un messaggio senza
  aprire la finestra.
- Con Spritzer già aperto il comando va alla finestra esistente, che viene in primo piano; da
  chiuso si avvia, ripristina la sessione salvata e poi applica il comando.
