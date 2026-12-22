# Finestra del prompt

La finestra del prompt aiuta a scrivere, controllare e inviare un prompt all'agente di
destinazione.

## Anteprima dell'ultima risposta

Dopo l'invio di un prompt la finestra mostra l'ultima risposta testuale dell'agente di
destinazione, presa dai fatti di sessione letti dal suo transcript:

- **in corso**: l'agente sta ancora lavorando al turno appena inviato (o sta usando strumenti);
  non c'è ancora una risposta finale da copiare;
- **pronta**: l'ultima risposta testuale dell'agente è disponibile; il testo si può copiare con
  «Copia» o portare nella sezione «Prima» con «Usa come nuovo Prima», per ripartire da lì con un
  nuovo prompt. Finché è in corso i due pulsanti sono spenti.

L'anteprima resta visibile finché la finestra non si chiude. Un agente senza lettore del
transcript o un transcript mancante non mostrano nessuna anteprima. L'anteprima non salva niente
su disco: resta solo in memoria per la durata della finestra.
