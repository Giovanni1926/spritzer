# Finestra del prompt

La finestra del prompt aiuta a scrivere e controllare il prompt prima di inviarlo al pane agente.
Le analisi e gli hook arrivano con le altre feature della finestra; questa pagina descrive lo
storico dei prompt.

## Storico dei prompt

Lo storico guarda i transcript delle sessioni degli agenti di AGENTI e ricorda i prompt scritti a
mano: niente skill, niente riassunti di compattazione, niente brief dei subagent.

Cosa ricava:

- **Passaggi ripetuti**: un testo che compare in almeno tre prompt passati diventa una nota, con
  il testo letto dai transcript e la proposta di trasformarlo in un comando slash o in una regola
  nei file di istruzioni. Se uno dei transcript è stato cancellato, la nota indica le sessioni
  senza testo.
- **Rapporti caratteri/token per modello**: aggregati per modello dalle risposte dei transcript,
  usati per stimare il peso dei prompt.
- **Co-occorrenze parole/file**: quali parole compaiono insieme agli stessi file nei prompt passati.
- **Correzioni e interruzioni**: ogni prompt è etichettato guardando il prompt successivo (una
  correzione esplicita) o l'interruzione dell'utente. Questi dati si usano solo oltre una soglia
  di casi (almeno 30), sotto non producono previsioni.

**Dove salva**: le impronte dei prompt in `%LOCALAPPDATA%\spritzer\prompt-history.json`. Su disco
non finisce mai il testo dei prompt: quando una nota deve mostrarlo, Spritzer lo rilegge dai
transcript. Per questo, se un transcript è stato cancellato, il passaggio ripetuto si riconosce
ancora dalle impronte, ma il testo non si può mostrare.
