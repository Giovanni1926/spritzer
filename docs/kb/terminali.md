# Terminali e pane

Ogni terminale è un pane con una ConPTY locale e un emulatore VT (libghostty). I pane si
dividono e si dispongono come in tmux; il prefisso dei comandi è `Ctrl+B` (l'elenco completo è in
[aspetto-e-impostazioni.md](aspetto-e-impostazioni.md#tasti)).

## Programmi avviabili

- Si apre un terminale dal menu `▾` della barra in alto («Nuova shell qui», o in una cartella
  scelta con la finestra di Windows), dal launcher (`Ctrl+B Spazio`), con `Ctrl+B c` e dal menu
  dell'intestazione. Il `+` accanto apre invece una [nuova conversazione](conversazioni.md).
- La scelta è raggruppata per tipo, con un'icona per voce:
  - **Shell**: PowerShell, Git Bash (se c'è Git for Windows), WSL con la scelta della
    distribuzione (se WSL è installato);
  - **Agenti**: Claude Code, Codex, opencode, GitHub Copilot CLI, Antigravity, ognuno con la sua
    icona (raggiera di Claude, fiore di OpenAI, cornice di opencode, visore di Copilot; per
    Antigravity un arco sollevato da terra con un punto sopra, su blu);
  - **SSH**: le connessioni salvate, per gruppo (vedi [ssh.md](ssh.md));
  - **Linux sandbox** (sotto).
- All'avvio Spritzer controlla quali CLI degli agenti sono installate: quelle mancanti restano
  nei menu disattivate con «non installato». I comandi si possono cambiare in `config.toml`
  (es. `opencode_command`, `copilot_command`, `antigravity_command`, di default `agy`). `agy` si
  cerca anche in `%LOCALAPPDATA%\agy\bin`.
- Un programma che esce con un errore entro 5 s dall'avvio (es. `claude` installato male) lascia
  nel pane il codice di uscita e le ultime righe scritte, invece di sparire.

## Marcature dei comandi

- Le shell avviate da Spritzer (PowerShell 7, Windows PowerShell e Git Bash) mandano le marcature
  OSC 133: il pane sa quali comandi sono stati eseguiti, quali righe sono il loro output e con
  che codice di uscita sono finiti (un cmdlet PowerShell fallito vale 1, un comando esterno dà il
  suo codice). Le altre shell (WSL, SSH, Linux sandbox, agenti) no.
- L'aspetto del prompt non cambia: le marcature sono invisibili. Se il prompt manda già le proprie
  marcature (oh-my-posh) si usano quelle, senza doppioni.
- Per Git Bash lo script dell'integrazione è in `%LOCALAPPDATA%\spritzer\shell-integration.bash`
  e la shell parte con `--init-file` al posto di `--login` (i profili di sistema e utente li legge
  lo script).
- Senza marcature (integrazione spenta o shell non riconosciuta) i comandi si riconoscono dalla
  riga `PS C:\…>`, senza codice di uscita.
- Le righe andate a capo solo per la larghezza del pane valgono come una sola, nel comando e
  nell'output (anche nel conteggio delle righe); gli a capo veri restano. Il prompt non fa parte
  del comando, nemmeno dopo aver ridimensionato il pane.
- Ogni comando finito con le marcature viene anche registrato per il suo workspace: alimenta il
  contesto dei prompt e lo strumento MCP `terminal_tail` (vedi
  [agenti.md](agenti.md#contesto-dei-prompt-comandi-dei-terminali)).
- Si spegne in Generali › Terminali e finestre › «Marcature dei comandi (OSC 133)»
  (`shell_integration` in `config.toml`, attiva di default); vale per le shell nuove.

## Pane

- Split verticale e orizzontale; il pane nuovo parte nella cartella del pane attivo.
- Ogni pane è una scheda con gli angoli arrotondati, nel tema del terminale (intestazione
  compresa), staccata dal fondo della finestra.
- Un programma che stampa senza sosta non ferma la finestra: l'output si smaltisce a piccoli
  giri e tasti e mouse passano sempre avanti. Lo stesso per un programma che non legge l'input:
  ciò che scrivi resta in coda senza bloccare.
- Focus con le frecce o con un click, ridimensionamento con `Alt`/`Ctrl`+frecce o trascinando i
  divisori, zoom, scambio, spostamento, chiusura.
- «Scambia» (`Ctrl+B o`, menu dell'intestazione compreso) resta come prima. Due terminali
  qualsiasi della pagina si scambiano anche dal menu («Scambia con…») o trascinando
  l'intestazione di uno al centro dell'altro: i riquadri (split e dimensioni) restano come sono, cambiano
  solo i terminali che contengono, il focus va al terminale scelto o trascinato e la disposizione
  si salva in `layout.json`. Con un solo pane in pagina, con un pane in zoom o se sono lo stesso
  non succede nulla.
- «Scambia con…», nel menu dell'intestazione sotto «Scambia», elenca gli altri terminali della
  pagina (numero di posizione in ordine di lettura e nome); scegliendone uno i due si scambiano e
  il focus va a quello del menu. Voce disattivata con un solo pane in pagina o in zoom; i
  terminali in background non compaiono.
- Trascinamento dell'intestazione (non sui pulsanti «–», «×», «⟳» né sulle piccole tab del
  riquadro), uguale per terminali e conversazioni: parte oltre 5 DIP; un'etichetta col nome segue
  il mouse e il cursore diventa quello di spostamento. Su un altro pane decide il punto:
  - vicino a un bordo (entro il 30% del riquadro; negli angoli vince il bordo più vicino) il
    trascinato si mette a sinistra, a destra, sopra o sotto. Lascia il suo posto al vicino, il pane
    di destinazione si divide a metà e le proporzioni degli altri restano;
  - al centro i due si scambiano.

  Il focus va al trascinato e la disposizione si salva. L'etichetta dice cosa succederà
  («Sinistra», «Destra», «Sopra», «Sotto», «Scambia») e il posto che il pane prenderà si evidenzia
  col colore d'accento. Se da quel lato uno dei due scenderebbe sotto 40 colonne o 8 righe, vale
  lo scambio; se il trascinato è già lì non cambia niente. Rilasciato sullo stesso pane, fuori dai
  pane (barra, explorer, editor) o con `Esc` annulla. Click, doppio click (rinomina), menu e pulsanti
  restano come prima. Con un solo pane in pagina, zoom o browser aperto il trascinamento non
  parte.
- Rilascio al centro del riquadro dei terminali in background: si scambia col terminale mostrato
  nel riquadro e il riquadro (con le sue piccole tab) si sposta con lui. Ai bordi vale come per gli
  altri pane.
- Rilascio su una tab in background della barra in alto: la tab si evidenzia; rilasciandola, il
  pane trascinato va in background al posto di quella tab e il terminale della tab prende il suo
  riquadro in pagina col focus. Rilascio sulla tab di un terminale già in pagina: scambio col suo
  pane. Sulle tab dei file non succede nulla.
- Colori: sfondo, testo, cursore, selezione e i 16 colori ANSI del terminale vengono dal tema
  del terminale (`terminal_theme` in `config.toml`, oppure il tema dell'app se vuoto o
  sconosciuto). Intestazione, bordo, barretta e pallino dello stato dell'agente restano del tema
  dell'app. Al cambio del tema (anche in anteprima) i terminali aperti si aggiornano subito; i
  terminali nuovi nascono col tema del terminale. Con il tema del terminale uguale a quello
  dell'app l'aspetto è quello di sempre (vedi
  [aspetto-e-impostazioni.md](aspetto-e-impostazioni.md#temi)).
- Aspetto: i pane hanno angoli arrotondati e un bordo neutro sottile, sono separati da 4 DIP del
  fondo della finestra e hanno lo stesso margine attorno all'area dei pane. Con più pane in
  pagina quello col focus ha il bordo nel colore d'accento; con un pane solo nessuno ce l'ha. Lo
  stato di un agente è una barretta colorata in cima e un pallino nell'intestazione (vedi
  [agenti.md](agenti.md#stato)), non più un contorno colorato attorno al pane. Il testo del
  terminale ha un margine di 8 DIP ai lati e di 4 sopra e sotto: comincia sulla stessa verticale
  del nome nell'intestazione e non tocca il bordo. Il carattere non cambia; a parità di finestra un
  pane mostra una o due colonne e una riga in meno rispetto a quando il margine era di 2.
- Intestazione del pane (28 DIP, stesso fondo del terminale): mostra cosa sta
  facendo (titolo o processo in primo piano), in grassetto leggero e colore pieno sul pane attivo,
  in grigio sugli altri; si rinomina con doppio click (campo arrotondato col bordo d'accento; il
  nome scelto resta e si salva finché non lo si azzera). Il menu del tasto destro offre split,
  zoom, scambia, «Scambia con…», chiudi, rinomina, invia in background.
- Pulsanti a destra, tutti uguali (icone di Windows in zone 24×20 arrotondate che si schiariscono
  sotto il mouse): «–» (in background, vedi [workspace.md](workspace.md)), «×» (chiude, rossa
  sotto il mouse; se un agente sta lavorando chiede conferma) e, solo se le variabili degli
  agenti sono cambiate, «⟳» arancione. Si cliccano su tutta l'altezza dell'intestazione.
- Il riquadro dei terminali in background mostra nell'intestazione delle pillole arrotondate: quella
  del terminale mostrato ha il fondo di selezione, le altre solo il nome in grigio.
- Mentre si trascina una voce dell'albero, il pane di destinazione ha un contorno d'accento di 3 DIP
  con gli stessi angoli arrotondati; trascinando l'intestazione di un pane il contorno è sul posto
  che prenderà.
- Il cursore del mouse cambia secondo la zona: I-beam sul testo, mano su tab e pulsanti, frecce
  sui divisori.

## Tastiera

- I tasti speciali sono codificati come in Ghostty; il protocollo tastiera kitty è rispettato.
- `Esc`, `Ctrl+S` e `Ctrl+X` arrivano ai programmi (Claude Code compreso), in qualunque ordine si
  premano.
- `Shift+Invio` va a capo senza inviare: `CSI 13;2u` se il programma ha attivato il protocollo
  kitty, altrimenti `ESC`+`CR`. Configurabile con `shift_enter` in `config.toml` (`auto`,
  `esc-cr`, `lf`, `cr`).
- `Ctrl+B` due volte invia `Ctrl+B` al terminale.
- IME: finestra di composizione e candidati sul cursore, composizione disegnata in linea; emoji e
  caratteri fuori dal BMP arrivano alla shell.

## Scorrimento, selezione e copia

Il comportamento di riferimento è quello di Windows Terminal.

- Rotella e `Shift+PgSu`/`PgGiù` scorrono lo storico. Nei programmi che attivano il mouse
  reporting (SGR/X10) click e rotella vanno al programma.
- Selezione col trascinamento, doppio click per la parola, triplo per la riga; `Shift`+click
  estende, `Alt`+trascinamento seleziona a blocco, `Ctrl+Shift+A` seleziona tutto. Nei programmi
  che catturano il mouse (Claude Code, Codex, vim) si seleziona con `Shift`+trascinamento.
- Copiando una selezione (anche con triplo click, `Ctrl+Shift+A`, copy mode o tasto destro) le
  righe mandate a capo solo dalla larghezza del pane tornano un'unica riga: vale sia per il
  testo andato a capo dal terminale sia per i comandi lunghi spezzati dalla shell (es. PSReadLine,
  con le marcature OSC 133 attive). Il triplo click su un comando così ne prende tutte le righe.
  Gli a capo veri restano e la selezione a blocco resta per colonne.
- `Ctrl+C` copia se c'è una selezione, altrimenti invia l'interruzione; `Ctrl+Shift+C` copia
  sempre. `Ctrl+V` e `Ctrl+Shift+V` incollano (bracketed paste).
- Tasto destro: copia se c'è una selezione, altrimenti incolla.
- La copia fatta dal programma (OSC 52: Claude Code, vim, tmux) finisce negli appunti di
  Windows; la lettura degli appunti via OSC 52 è ignorata.
- Copy mode (`Ctrl+B [`): movimenti vi, `v`/Spazio per selezionare, `y`/Invio per copiare,
  `Esc`/`q` per uscire; indicatore COPY.
- Ricerca nel testo e nello storico con `Ctrl+Shift+F`.

## Link

- URL nelle righe visibili e link OSC 8 si sottolineano al passaggio, con il cursore a manina;
  `Ctrl`+click li apre.
- Anche i percorsi di file nel testo si sottolineano al passaggio, con la manina: assoluti di
  Windows (`C:\…`, `\\server\condivisione\…`), quelli che iniziano con `./`, `../` o `/`, i nomi
  relativi con estensione (`src/app.rs`, `Cargo.toml`) e, fra virgolette, anche quelli con spazi
  (`"C:\Program Files\app.exe"`, virgolette escluse dal link). Il suffisso `:riga:colonna` dei
  compilatori resta fuori dal link e non si usa in apertura. Numeri di versione (`1.2.3`), `e.g.`
  e nomi di dominio non contano come percorsi. Se lo stesso testo è un link OSC 8 o un URL, vale
  quello.
- `Ctrl`+click su un percorso lo risolve dalla cartella corrente del pane (quella che la shell
  comunica con OSC 7): un file si apre nell'editor, mostrando il pannello se era nascosto e
  riusando la tab se è già aperto; una cartella si espande e si seleziona nell'albero (se è fuori
  dalla cartella del workspace si mostra solo il pannello); un percorso inesistente non fa nulla.
  Non valgono i percorsi di macchine remote (WSL, SSH).
- `localhost` e `127.0.0.1` si aprono nel browser di debug interno, gli altri nel browser di
  sistema (configurabile, vedi [browser.md](browser.md)).

## File trascinati sul terminale

- Da Esplora risorse o dall'albero dei file sul pane sotto il mouse (anche se non è quello
  attivo).
- Nei terminali locali si incolla il percorso: più file separati da spazi, tra `"…"` per cmd,
  PowerShell e agenti, tra `'…'` per le shell POSIX. In WSL il percorso diventa
  `/mnt/<unità>/…`; nella Linux sandbox `/work/…` se il file è nella cartella montata,
  altrimenti un avviso nella barra di stato.
- Nei pane SSH parte invece il caricamento sulla macchina remota (vedi [ssh.md](ssh.md)).

## Linux sandbox

Un Linux (Alpine aarch64) che gira in WebAssembly dentro il WebView2 di Spritzer, con unkernel:
non servono WSL, Node, Deno né virtualizzazione.

- Voce «Linux sandbox» nel `▾` e nel launcher, sempre disponibile; intestazione e tab
  dicono «Linux sandbox». Boot senza log del kernel.
- La cartella del pane è montata su `/work`, modificabile (creare, scrivere, rinominare,
  cancellare, sempre dentro la cartella).
- Rete tramite un server locale dell'app (solo 127.0.0.1).
- Un errore di avvio si mostra in rosso nel pane, che si chiude al primo tasto.
- Scheda «Linux sandbox» delle impostazioni (`[sandbox]` in `config.toml`, vale per le sandbox
  nuove): memoria (512 MB – 4 GB), CPU (1 – 16), rete sì/no, cosa montare su `/work` (solo
  cartelle di progetto, la cartella del pane, una cartella fissa `mount_dir`, nessuna). Con «solo
  cartelle di progetto» non si montano mai la home, i suoi antenati, la radice di un disco,
  `AppData`, `.ssh` e le cartelle di sistema; il pane avvisa quando non monta nulla.
- Le variabili `$env` non si passano alla sandbox.
- Chiuso l'ultimo pane sandbox, il WebView2 nascosto viene chiuso e la sandbox non occupa più
  memoria; riaprendo un pane sandbox il WebView2 riparte normalmente.
