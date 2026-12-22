# Finestra del prompt

La finestra del prompt serve a scrivere e controllare il testo prima di inviarlo a un agente.

## Affermazioni sul progetto verificate

Prima che il prompt parta, le affermazioni sul progetto vengono controllate e ognuna ha un
esito: **confermato**, **smentito** oppure **non verificabile**. Le affermazioni non verificabili
non danno note (per esempio «in produzione funziona»).

I controlli riguardano:

- l'esistenza di un file citato;
- la posizione di un simbolo («`paste_text` sta in `app.rs`»);
- le relazioni fra simboli («`forward_notes` chiama `paste_text`»: un uso dentro il corpo del
  chiamante, fra la sua definizione e quella successiva);
- la quantità di righe di un file;
- l'esito dei test rispetto all'ultimo comando eseguito nel terminale («il test ora passa»);
- il lavoro già committato («ho già fatto il commit»), controllato con lo stato di git;
- le tabelle e le colonne del database («la tabella ordini ha la colonna stato»).

Le affermazioni confermate di solito non danno note; fanno eccezione i file oltre il limite di
righe dichiarato dal progetto, che ricevono una nota con il numero di righe prima dei test e il
limite.

Le smentite hanno una nota con la correzione proposta e il pulsante «Aggiungi la correzione»,
che scrive il dato vero fra i riferimenti del prompt (per esempio la posizione vera di un
simbolo, l'uscita vera dell'ultimo comando, l'elenco delle colonne della tabella).
