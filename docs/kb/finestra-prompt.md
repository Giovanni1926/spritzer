# Finestra del prompt

La finestra del prompt mostra le note del lint sul testo che stai scrivendo e le analisi sul
prompt prima dell'invio all'agente.

## Lista di controllo delle note

Ogni nota del lint ha una casella «fatto/ignorato». Spuntandola la nota resta visibile in grigio,
ma esce dal conteggio dei punti ancora aperti; togliendo la spunta torna nel conteggio.

Il pulsante «Inserisci come checklist nel testo» aggiunge al testo del «Prima» un elenco
Markdown `- [ ]` con i soli punti non spuntati, nella forma «Titolo: «estratto»». Se tutte le
note sono spuntate il testo non cambia.

L'ignoramento si ricorda per workspace: una nota equivalente (stessa regola e stesso estratto
segnalato, senza badare a maiuscole e spaziature) torna spuntata anche quando il testo viene
modificato o in un prompt successivo dello stesso workspace. In un altro workspace invece
riparte non spuntata. A nuovo invio le spunte del prompt corrente si azzerano; il ricordo delle
note ignorate nel workspace resta.
