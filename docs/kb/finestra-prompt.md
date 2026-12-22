# Finestra del prompt

Finestra per scrivere un prompt lungo con l'anteprima delle note prima dell'invio.

## Tipo di compito e caselle mancanti

La finestra riconosce che tipo di compito chiede il prompt, dalle parole e dai verbi italiani
o inglesi:

- bug: correggere un errore, un crash, un test che non passa;
- feature: aggiungere o cambiare una funzione;
- refactor: rinominare, spostare, semplificare, riorganizzare;
- domanda: chiedere un perche', un come o una spiegazione (per esempio "perche' il pannello del
  consumo mostra il 50%?"). Per una domanda non ci sono caselle da compilare e la consegna e' una
  risposta;
- revisione: rivedere modifiche, un diff, un branch o una PR;
- documentazione: aggiornare una guida, un README o dei commenti.

Per ogni tipo elenca le caselle che mancano nel prompt, in italiano o in inglese secondo la lingua
dell'interfaccia:

- bug: comportamento osservato, riproduzione, verifica; un log o uno stack trace coprono il
  comportamento osservato e la riproduzione;
- feature: punto di avvio (menu, pulsante, scorciatoia, finestra) e cosa fa e su quali dati;
- refactor: perimetro e comportamento invariato;
- revisione: cosa rivedere e cosa controllare;
- documentazione: documento da aggiornare e cosa spiegare.

Se il prompt dichiara un perimetro ("modifica solo `src/entity/sql.rs`"), la finestra lo ricorda
e non chiede il perimetro nei refactor; il limite vale per quel file o per i file sotto quella
cartella. Un nome di file senza cartella vale per quel nome ovunque.

Quando si e' su un branch condiviso (`main`, `master`, `develop`, `trunk`) e il prompt di un
compito diverso da una domanda non dice come consegnare, la finestra avvisa di indicare la
consegna: commit, branch nuovo, push o PR. Se la consegna e' gia' scritta nel prompt, l'avviso non
compare. Nei refactor senza perimetro dichiarato la finestra ricorda di dire se la modifica resta
in un solo file o tocca anche chi lo chiama.
