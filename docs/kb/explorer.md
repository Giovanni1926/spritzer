# Explorer dei file

Albero della cartella del pane attivo (o del workspace, se non ha terminali), nella colonna di
sinistra sotto i workspace. È visibile già al primo avvio; il pulsante lo nasconde e la scelta
resta per le aperture successive (`explorer` in `config.toml`). Per i file aperti vedi
[editor.md](editor.md).

## Albero

- Cartelle espandibili; un file si apre al rilascio del click (trascinandolo non si apre).
- Si aggiorna da solo quando file e cartelle cambiano fuori da Spritzer (agenti, terminali, altri
  programmi): rilegge solo le cartelle visibili, ignora `.git`, `target`, `node_modules`.
- Pulsanti nell'intestazione: espandi tutto, comprimi tutto, mostra il file aperto nell'albero
  (espande fino al file dell'editor attivo e lo seleziona).
- Il testo dell'albero ha una sua grandezza nelle impostazioni («Testo degli explorer»).

## Operazioni sui file

Menu del tasto destro su una riga; sul vuoto le voci valgono per la radice.

- Nuovo file e nuova cartella con una riga da compilare direttamente nell'albero: Invio crea, Esc
  o click fuori annulla, nome validato. Il file nuovo si apre nell'editor, la cartella si espande.
- Rinomina in linea con il nome selezionato; editor, anteprima e diff del file passano al nome
  nuovo.
- Eliminazione con conferma (una cartella con tutto il contenuto); l'editor del file eliminato
  si chiude.
- «Nuova richiesta API…» crea un file `.http` (vedi [api.md](api.md)).
- Avvisi e conferme nel tema dell'app.

## Trascinamento

- Dentro l'albero: rilascio su una cartella (o sulla radice nel vuoto) sposta, con `Ctrl` copia;
  la destinazione si evidenzia; una cartella non si sposta dentro sé stessa. Editor e anteprima
  seguono il file spostato.
- Da Esplora risorse all'albero: copia nella cartella sotto il mouse.
- Dall'albero a Esplora risorse o ad altre app: copia.
- Dall'albero a un terminale: come un file trascinato da Windows (vedi
  [terminali.md](terminali.md#file-trascinati-sul-terminale)).

## Copia, taglia e incolla

- `Ctrl+C`, `Ctrl+X`, `Ctrl+V` con l'albero che ha la tastiera, o le voci del menu; un elemento
  alla volta (niente selezione multipla).
- Usa gli appunti di Windows in formato file: si incolla nell'albero ciò che si copia in Esplora
  risorse e viceversa.
- Nella stessa cartella si crea «nome - copia»; se il nome esiste già altrove si sceglie fra
  sovrascrivi, mantieni entrambi, annulla.
- Le copie grandi non bloccano l'interfaccia.

## Git e worktree

- Nel pannello il branch corrente; nell'albero i file modificati, aggiunti, eliminati o non
  tracciati sono evidenziati.
- Sezione MODIFICHE (colonna di destra) con i file toccati, stile `git status`: un click apre il
  diff in sola lettura (vedi [editor.md](editor.md#diff)); dall'albero il file si apre normale.
  Le cartelle non tracciate non sono una voce sola: compaiono uno per uno i file al loro interno
  (anche nelle sottocartelle), con il percorso relativo completo; i file e le cartelle ignorati da
  `.gitignore` non compaiono. Al massimo 8 righe visibili, il resto scorre. Nell'albero la
  cartella non tracciata resta marcata con tutto il suo contenuto.
- Nuovo workspace in un nuovo worktree con un nuovo branch dal menu ▾; i workspace mostrano branch
  e worktree. Chiudendo il workspace il worktree si rimuove, dopo conferma.
