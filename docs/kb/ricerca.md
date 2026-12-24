# Ricerca nel workspace

## Indice

- Ogni workspace ha un indice di file, testo e simboli (`.spx` in
  `%LOCALAPPDATA%\spritzer\index`); due workspace sulla stessa cartella lo condividono. Le
  ricerche usano solo l'indice del proprio workspace.
- La prima indicizzazione gira in background e non blocca mai l'app; poi l'indice si aggiorna da
  solo quando i file cambiano. Se l'app si chiude a metà, riparte dall'ultimo checkpoint.
- Barra di stato: avanzamento in percentuale, pausa e ripresa; l'indicatore vale per qualunque
  workspace («+N in coda ▾»). Un click apre il pannello della coda: in corso (file fatti, tempo
  stimato, «ripreso dal checkpoint»), in coda nell'ordine in cui partiranno, pronti e non
  disponibili; pausa globale, click su una riga attiva quel workspace.
- Finché l'indice non è pronto tutto funziona lo stesso con una scansione diretta: risultati
  esatti, solo più lenti.
- Gli indici dei workspace non attivi si scaricano dalla RAM dopo 10 s.
- Velocità dell'indicizzazione (`index_speed` in `config.toml`, oppure Impostazioni › Sistema ›
  «Velocità dell'indicizzazione»):
  - `gentle` (predefinita): al più 2 lettori in parallelo, piccole pause fra i file (più lunghe
    quando le letture rallentano e di nuovo brevi quando tornano veloci), priorità di I/O molto
    bassa e CPU bassa, per non saturare disco e CPU e non bloccare Esplora risorse e la barra di
    Start, anche con l'antivirus;
  - `normal`: al più 4 lettori, una pausa minima e priorità di I/O bassa;
  - `fast`: come prima, fino a 8 lettori, priorità di CPU bassa, nessuna pausa e I/O normale.
  Il cambio vale per le prossime indicizzazioni (le ricerche partono subito col nuovo profilo);
  barra di avanzamento, pausa e pannello della coda funzionano allo stesso modo in tutte le
  modalità. Un valore sconosciuto in `config.toml` vale `gentle`.
- Con un antivirus aggressivo la prima indicizzazione di un progetto grande può durare decine di
  minuti (di più in modalità gentile).

## Cerca file (doppio Shift)

- Popup centrato (azione `find-file`) che si allarga col testo; ricerca fuzzy a salti (`FiTr` →
  `file_tree.rs`).
- Due sezioni: «FILE» (i primi 6 più «altri N file…») e «TESTO NEI FILE» (da 3 caratteri: un
  file per riga con numero di occorrenze e prima riga trovata). `Tab` cambia sezione, Invio apre il
  file alla prima occorrenza.
- Pulsanti «Aa» maiuscole/minuscole, «ab» parola intera, «.*» espressione regolare.
- Il campo si usa come un campo di testo (copia, taglia, incolla); si può cercare uno snippet su
  più righe incollandolo o andando a capo con `Shift+Invio`.

## Cerca nei file

`Ctrl+Alt+F` («Find in Path»): sottostringa, maiuscole/minuscole (`Alt+C`), parola intera
(`Alt+W`), regex (`Alt+R`), combinabili; risultati che arrivano man mano con l'anteprima delle
righe.

## File non salvati

Buffer modificati, console momentanee e documenti mai salvati si cercano in memoria al posto del
disco, in tutte le ricerche e nel `Ctrl+click`.

## Definizioni e usage

`Ctrl+click` nell'editor su un nome, nei file di linguaggi noti: salta alla definizione o mostra il
popup degli usage (esclusi commenti e stringhe). Nell'editor SQL il `Ctrl+click` su una tabella fa
altro (vedi [sql.md](sql.md#editor-sql)).

## Riferimenti nel prompt

In Prompt Cleaner i nomi scritti nella richiesta diventano riferimenti del «Dopo»:

- I nomi fra backtick, i percorsi (anche con `:riga`), i nomi di simbolo in `snake_case` o
  `CamelCase` e le tabelle del catalogo SQL si cercano nell'indice e nel catalogo; un simbolo con
  una sola definizione diventa `file:riga`.
- Un nome con più definizioni mostra una nota «Scegli» con i candidati. Se il materiale incollato
  nomina uno solo di quei file (per esempio il percorso o il modulo `entity::sql`), quella
  definizione si sceglie senza domanda.
- Un nome senza corrispondenze esatte ma con uno vicino mostra una nota «Forse `nome`» con la
  posizione del simbolo più simile; un nome di tabella inesistente fa lo stesso fra le tabelle
  lette del catalogo.
- «questo file» punta al documento attivo nell'editor; «l'errore» all'ultimo errore del pane di
  destinazione o, se non c'è, delle shell nella stessa cartella; «ieri» ai commit del giorno prima
  che toccano i file citati nel prompt.
- I riferimenti e le note valgono per il workspace aperto e non modificano i file.
