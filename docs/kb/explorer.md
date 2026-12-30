# Explorer dei file

Albero della cartella del pane attivo (o del workspace, se non ha terminali), nella colonna di
sinistra sotto i workspace. È visibile già al primo avvio; il pulsante lo nasconde e la scelta
resta per le aperture successive (`explorer` in `config.toml`). Per i file aperti vedi
[editor.md](editor.md).

## Albero

- In cima il titolo «File · <cartella>» in grassetto leggero, col nome della cartella com'è.
- Le cartelle si leggono fuori dal thread della finestra: su un disco lento o una condivisione
  di rete compare «Caricamento…» e la finestra resta reattiva. Lo stesso vale per elimina,
  annulla (`Ctrl+Z`), ripeti e incolla: la riga resta spenta finché il lavoro non finisce.
- Cartelle espandibili; un file si apre al rilascio del click (trascinandolo non si apre). Il file
  aperto, la riga selezionata e quella sotto il mouse sono riquadri arrotondati rientrati dai
  bordi; il file aperto ha un trattino d'accento a sinistra.
- Si aggiorna da solo quando file e cartelle cambiano fuori da Spritzer (agenti, terminali, altri
  programmi): rilegge solo le cartelle visibili, ignora `.git`, `target`, `node_modules`.
- Pulsanti nell'intestazione: espandi tutto, comprimi tutto, mostra il file aperto nell'albero
  (espande fino al file dell'editor attivo e lo seleziona).
- Il testo dell'albero ha una sua grandezza nelle impostazioni («Testo degli explorer»).
- Selezione multipla come in Esplora risorse: `Ctrl`+click aggiunge o toglie una voce (le
  cartelle non si aprono), `Shift`+click seleziona dalla voce attiva a quella cliccata (con
  `Ctrl+Shift` l'intervallo si aggiunge), `Ctrl+A` seleziona tutte le voci visibili, `Esc` svuota
  la selezione. Il click semplice lascia selezionata solo la voce cliccata e la apre come sempre;
  il click nel vuoto svuota la selezione. Le voci selezionate hanno tutte lo stesso alone, visibile
  quando la tastiera è sull'albero. Chiudere una cartella toglie dalla selezione le voci che
  conteneva; le voci eliminate o rinominate fuori da Spritzer escono da sole.

## Operazioni sui file

Menu del tasto destro su una riga; sul vuoto le voci valgono per la radice.

- Nuovo file e nuova cartella con una riga da compilare direttamente nell'albero: Invio crea, Esc
  o click fuori annulla, nome validato. Il file nuovo si apre nell'editor, la cartella si espande.
- Rinomina in linea: la riga diventa un campo di testo completo, con il nome intero selezionato
  all'apertura (il primo carattere scritto lo sostituisce). Frecce sinistra/destra, `Home`/`Fine`,
  selezione con `Shift`+frecce e col mouse (click, doppio click per la parola, triplo click per
  tutto il nome, trascinamento), `Ctrl+A`, `Ctrl+C`/`Ctrl+X`/`Ctrl+V` e `Ctrl+Ins`/`Maiusc+Ins`,
  `Canc`. Invio conferma, Esc o click fuori annulla; editor, anteprima e diff del file passano al
  nome nuovo.
- Eliminazione con conferma (una cartella con tutto il contenuto); l'editor del file eliminato
  si chiude. `Canc` con la tastiera sull'albero elimina le voci selezionate.
- Con più voci selezionate, Copia, Taglia ed Elimina del menu su una voce selezionata valgono per
  tutta la selezione (su una voce non selezionata solo per quella); l'eliminazione chiede una sola
  conferma («Eliminare definitivamente N elementi?») e, se qualche voce non si elimina, gli errori
  arrivano in un solo avviso. Le voci dentro una cartella selezionata vanno con lei e non si
  contano a parte. Rinomina vale sempre per una voce.
- «Copia come percorso» (solo su una riga, non sul vuoto) copia negli appunti il percorso assoluto
  come testo; con più voci selezionate ne copia uno per riga, senza i figli delle cartelle
  selezionate. Se gli appunti non sono disponibili compare un avviso.
- Annulla e rifai: con la tastiera sull'albero `Ctrl+Z` annulla l'ultima operazione sui file
  fatta dall'albero (eliminazione, spostamento, copia/incolla, trascinamento), `Ctrl+Y` o
  `Ctrl+Maiusc+Z` la rifà. Editor, anteprima e albero seguono i percorsi ripristinati e un
  messaggio nella barra di stato dice cosa è stato annullato o rifatto. Eliminazioni e
  sovrascritture restano annullabili finché l'app è aperta (l'originale sta in una copia
  temporanea, tolta alla chiusura); una nuova operazione azzera quelle rifacibili.
- «Nuova richiesta API…» crea un file `.http` (vedi [api.md](api.md)).
- Avvisi e conferme nel tema dell'app.

## Trascinamento

- Dentro l'albero: rilascio su una cartella (o sulla radice nel vuoto) sposta, con `Ctrl` copia;
  la destinazione si evidenzia; una cartella non si sposta dentro sé stessa. Editor e anteprima
  seguono il file spostato.
- Trascinando una voce selezionata si spostano (con `Ctrl` si copiano) tutte le voci selezionate,
  che restano selezionate nella cartella di arrivo; trascinando una voce non selezionata si
  seleziona e si sposta solo quella. Accanto al mouse compare «N elementi». Un click senza
  trascinare su una voce della selezione lascia selezionata solo quella.
- Da Esplora risorse all'albero: copia nella cartella sotto il mouse.
- Dall'albero a Esplora risorse o ad altre app: copia.
- Dall'albero a un terminale (anche più voci): come file trascinati da Windows (vedi
  [terminali.md](terminali.md#file-trascinati-sul-terminale)).

## Copia, taglia e incolla

- `Ctrl+C`, `Ctrl+X`, `Ctrl+V` con l'albero che ha la tastiera, o le voci del menu: copia e
  taglia valgono per tutte le voci selezionate, incolla va nella cartella della voce attiva.
- Usa gli appunti di Windows in formato file: si incolla nell'albero ciò che si copia in Esplora
  risorse e viceversa.
- Nella stessa cartella si crea «nome - copia»; se il nome esiste già altrove si sceglie fra
  sovrascrivi, mantieni entrambi, annulla.
- Le copie grandi non bloccano l'interfaccia.

## Git e worktree

- Nel pannello il branch corrente; nell'albero i file modificati, aggiunti, eliminati o non
  tracciati sono evidenziati.
- Sezione «Modifiche · branch» (colonna di destra) con i file toccati, stile `git status`: un click apre il
  diff in sola lettura (vedi [editor.md](editor.md#diff)); dall'albero il file si apre normale.
  Le cartelle non tracciate non sono una voce sola: compaiono uno per uno i file al loro interno
  (anche nelle sottocartelle), con il percorso relativo completo; i file e le cartelle ignorati da
  `.gitignore` non compaiono. Al massimo 8 righe visibili, il resto scorre. Nell'albero la
  cartella non tracciata resta marcata con tutto il suo contenuto.
  A colonna chiusa restano il numero dei file e la lettera di ognuno; branch e percorso intero si
  leggono fermando il mouse sopra.
- Nuovo workspace in un nuovo worktree con un nuovo branch dal menu ▾; i workspace mostrano branch
  e worktree. Chiudendo il workspace il worktree si rimuove, dopo conferma.
