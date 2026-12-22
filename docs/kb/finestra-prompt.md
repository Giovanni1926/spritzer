# Finestra del prompt

## Coda di invio

- Se l'agente di destinazione sta lavorando, un prompt inviato entra nella coda di quel pane con
  stato «in coda» (in quel caso l'avviso «finirà in coda» non compare più). Ogni pane ha la sua
  coda, al massimo 20 prompt in attesa.
- Alla fine del turno parte il successivo, uno per turno, con il testo intero in un solo
  messaggio.
- Il pannello della coda permette di riordinare le voci, rimuoverle e «invia ora» (scrive subito
  il prompt nel pane).
- Alla chiusura del pane la coda si svuota e la barra di stato avvisa quanti messaggi non sono
  stati inviati. Se l'agente esce la coda si ferma: le voci restano in attesa senza finire nella
  shell, si possono ancora riordinare e rimuovere, e ripartono se nel pane torna un agente.
- La coda sta solo in memoria (si perde chiudendo Spritzer) e non ha un file di dati.
