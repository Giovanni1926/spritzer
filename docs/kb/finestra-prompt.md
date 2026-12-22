# Finestra del prompt

## Piano a micro-prompt

Quando il prompt contiene un elenco numerato (almeno due voci, da 1 in fila, scritte `1.` o
`1)`), il comando «Dividi in passi» lo trasforma in una sequenza di micro-prompt separati: ogni
voce diventa un passo, mentre il testo fuori dall'elenco (prima e dopo) resta come contesto
comune e viene ripetuto prima di ogni passo. Le voci su più righe e gli elenchi annidati restano
insieme; i numeri dentro i blocchi di codice non contano.

L'anteprima mostra i passi: si può modificare il testo di ciascuno e cambiarne l'ordine.

L'invio del primo passo chiede conferma. Dopo l'invio la finestra aspetta che l'agente finisca il
turno (il segnale `done` o la comparsa di una risposta) prima di mandare il passo successivo; ogni
passo reinvia il contesto comune. Se l'attesa supera il timeout (due minuti), il piano si ferma e
compare «Continua»: premendolo si manda il passo successivo (o si chiude se era l'ultimo). In
qualsiasi momento si può annullare il piano; un errore lo ferma e restano visibili il passo e il
messaggio d'errore. A fine piano, annullamento o errore non parte altro.
