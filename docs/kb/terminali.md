# Terminali e pane

Ogni terminale è un pane con una ConPTY locale e un emulatore VT (libghostty). I pane si
dividono e si dispongono come in tmux; il prefisso dei comandi è `Ctrl+B` (l'elenco completo è in
[aspetto-e-impostazioni.md](aspetto-e-impostazioni.md#tasti)).

## Programmi avviabili

- Si apre un terminale dal `+` della barra in alto, dal menu `▾` accanto («Nuova shell qui», o in
  una cartella scelta con la finestra di Windows), dal launcher (`Ctrl+B Spazio`) e dal
  menu dell'intestazione.
- La scelta è raggruppata per tipo, con un'icona per voce:
  - **Shell**: PowerShell, Git Bash (se c'è Git for Windows), WSL con la scelta della
    distribuzione (se WSL è installato);
  - **Agenti**: Claude Code, Codex, opencode, GitHub Copilot CLI;
  - **SSH**: le connessioni salvate, per gruppo (vedi [ssh.md](ssh.md));
  - **Linux sandbox** (sotto).
- All'avvio Spritzer controlla quali CLI degli agenti sono installate: quelle mancanti restano
  nei menu disattivate con «non installato». I comandi si possono cambiare in `config.toml`
  (es. `opencode_command`, `copilot_command`).
- Un programma che esce con un errore entro 5 s dall'avvio (es. `claude` installato male) lascia
  nel pane il codice di uscita e le ultime righe scritte, invece di sparire.

## Pane

- Split verticale e orizzontale; il pane nuovo parte nella cartella del pane attivo.
- Focus con le frecce o con un click, ridimensionamento con `Alt`/`Ctrl`+frecce o trascinando i
  divisori, zoom, scambio, chiusura.
- «Scambia» (`Ctrl+B o`, menu dell'intestazione compreso) resta come prima. Due terminali
  qualsiasi della pagina si scambiano anche dal menu («Scambia con…») o trascinando
  l'intestazione di uno sull'altro: i riquadri (split e dimensioni) restano come sono, cambiano
  solo i terminali che contengono, il focus va al terminale scelto o trascinato e la disposizione
  si salva in `layout.json`. Con un solo pane in pagina, con un pane in zoom o se sono lo stesso
  non succede nulla.
- «Scambia con…», nel menu dell'intestazione sotto «Scambia», elenca gli altri terminali della
  pagina (numero di posizione in ordine di lettura e nome); scegliendone uno i due si scambiano e
  il focus va a quello del menu. Voce disattivata con un solo pane in pagina o in zoom; i
  terminali in background non compaiono.
- Trascinamento dell'intestazione (non sui pulsanti «–», «×», «⟳» né sulle piccole tab del
  riquadro): parte oltre 5 DIP; un'etichetta col nome segue il mouse, la destinazione (pane o tab)
  si evidenzia col colore d'accento e il cursore diventa quello di spostamento. Rilasciato su un
  altro pane si scambia col focus al trascinato; rilasciato sullo stesso pane, fuori dai pane
  (barra, explorer, editor) o con `Esc` annulla. Click, doppio click (rinomina), menu e pulsanti
  restano come prima. Con un solo pane in pagina, zoom o browser aperto il trascinamento non
  parte.
- Rilascio sul riquadro dei terminali in background: si scambia col terminale mostrato nel
  riquadro e il riquadro (con le sue piccole tab) si sposta con lui.
- Rilascio su una tab in background della barra in alto: la tab si evidenzia; rilasciandola, il
  pane trascinato va in background al posto di quella tab e il terminale della tab prende il suo
  riquadro in pagina col focus. Rilascio sulla tab di un terminale già in pagina: scambio col suo
  pane. Sulle tab dei file non succede nulla.
- Intestazione del pane: mostra cosa sta facendo (titolo o processo in primo piano); si rinomina
  con doppio click (il nome scelto resta e si salva finché non lo si azzera). Il menu del tasto
  destro offre split, zoom, scambia, «Scambia con…», chiudi, rinomina, invia in background.
- Pulsanti «–» (in background, vedi [workspace.md](workspace.md)) e «×» (chiude; se un agente
  sta lavorando chiede conferma).
- Il cursore del mouse cambia secondo la zona: I-beam sul testo, mano su tab e pulsanti, frecce
  sui divisori.

## Tastiera

- I tasti speciali sono codificati come in Ghostty; il protocollo tastiera kitty è rispettato.
- `Ctrl+S` e `Ctrl+X` arrivano ai programmi (Claude Code compreso).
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

- Voce «Linux sandbox» nel `+`/`▾` e nel launcher, sempre disponibile; intestazione e tab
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
