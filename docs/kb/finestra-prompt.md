# Finestra del prompt

La finestra del prompt si apre dal menu «Strumenti», dal menu dell'intestazione di un pane
agente e dalla proposta all'incolla lungo; non ha una scorciatoia. Nel «Prima» si scrive o si
incolla il prompt, nel «Dopo» si vede il testo che partirà con le sue note, e «Invia a» lo manda
all'agente scelto.

## Invio a più destinazioni

Dalla finestra si possono scegliere più pane agente attivi della tab corrente e inviare il «Dopo»
a ciascuno:

- l'elenco mostra i pane agente attivi della tab corrente con il loro stato: pronto, al lavoro,
  dialogo aperto, agente uscito;
- si selezionano e deselezionano le destinazioni volute; senza nessuna destinazione scelta
  l'invio resta disattivato;
- il «Dopo» si ricalcola per ogni destinazione con il proprio contesto (i fatti della sessione,
  la scadenza della cache e il costo nella moneta dell'agente), quindi due destinazioni possono
  ricevere testi diversi;
- l'invio è sequenziale, una destinazione alla volta, e l'esito è riportato per ciascuna;
- una destinazione non più valida al momento del suo turno viene saltata con una nota: se mostra
  un dialogo aperto (richiesta di permesso, domanda, approvazione del piano) o se l'agente è
  uscito;
- annullando la scelta a più destinazioni non parte nessun invio; annullando durante l'invio non
  partono le destinazioni rimanenti;
- a fine invio, anche se parziale, la finestra torna alla destinazione singola: la prima
  destinazione che ha ricevuto il «Dopo», altrimenti quella scelta prima.
