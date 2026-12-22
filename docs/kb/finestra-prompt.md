# Finestra del prompt

La finestra del prompt serve a scrivere un prompt lungo e a vederne l'anteprima prima
dell'invio (vedi le sezioni della finestra «Prima» e «Dopo»).

## Allegati e riferimenti dal workspace

Nell'area «Prima» si possono trascinare file, cartelle o la selezione dell'albero dei file del
workspace:

- un file aggiunge un riferimento al file; se si trascina un intervallo di righe il riferimento è
  `file:inizio-fine`, per una cartella è la cartella (`cartella/`);
- tenendo `Ctrl` mentre si trascina un file si include il suo contenuto come blocco nel «Dopo»;
- l'elenco degli allegati mostra una voce per elemento, che si toglie con il pulsante «×»;
- un file inesistente o binario non si aggiunge e produce una nota;
- gli allegati sono al massimo 10: oltre il limite il nuovo elemento non si aggiunge e compare una
  nota.

All'invio i riferimenti e i blocchi inclusi si aggiungono in coda al testo del «Dopo»; senza
allegati il «Dopo» resta uguale al testo scritto.
