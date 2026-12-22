# Richieste REST e SOAP

## Menu Strumenti

L'icona con la chiave inglese in alto a destra apre: nuova richiesta REST, nuova richiesta SOAP,
nuovo foglio SQL (con la scelta della connessione), connessioni SQL, finestra del prompt.

## File `.http`

Ogni chiamata è un file `.http` del progetto, nel formato dei client REST di VS Code e JetBrains
(più richieste separate da `###`, `# @name`, `@var = valore`, commenti e script conservati). Si
crea con «Nuova richiesta API…» nel menu dell'explorer (modello REST o SOAP).

- Vista «Modulo» (predefinita) e vista «Sorgente» (testo, con evidenziazione); il file resta
  l'unica fonte: Salva, annulla e conferma alla chiusura come nell'editor.
- Request: metodo, URL con le `{{variabili}}` evidenziate, «Invia» o `Ctrl+Invio`, schede
  Params (sincronizzata con la query dell'URL), Header, Auth (Nessuna, Basic, Bearer), Body
  (nessuno, JSON, XML, testo, form, con «Formatta»), SOAP, Variabili. Tabelle chiave/valore
  modificabili in linea.
- Variabili: `@nome = valore`, ambienti da `http-client.env.json` e
  `http-client.private.env.json`, `{{$uuid}}`, `{{$timestamp}}`, `{{$randomInt}}`.
- SOAP: versione 1.1/1.2, «Importa WSDL…» (URL o file) con l'elenco delle operazioni e la busta
  generata, `SOAPAction`, `Content-Type` e URL del servizio.
- L'invio va in background; «Annulla» scarta la risposta.
- Response: stato colorato, tempo, dimensione; schede Body (JSON/XML formattati), Header, Grezzo;
  «Copia»; divisore trascinabile. Anche le risposte non 2xx si mostrano.
- Aspetto: lo stesso dei pannelli interni (impostazioni, SQL). Richiesta, ambiente e metodo sono
  elenchi a discesa arrotondati con la freccia in giù (il metodo nel suo colore: GET verde, POST
  giallo, DELETE rosso…); l'URL è un campo arrotondato che in modifica ha il bordo e l'anello
  d'accento; «Invia» è il pulsante pieno nel colore d'accento. Le schede sono pillole, l'attiva
  evidenziata. Nessuna/Basic/Bearer, il tipo di corpo e SOAP 1.1/1.2 sono pulsanti a interruttore,
  quello scelto col fondo e il bordo d'accento. Le tabelle chiave/valore hanno i titoli delle
  colonne in grassetto piccolo, un filo fra le righe e la riga sotto il mouse evidenziata; la
  «✕» che elimina la riga diventa rossa sotto il mouse.
- La risposta comincia con una fascia del colore delle barre: stato in grassetto nel colore del
  codice (2xx verde, 3xx giallo, altri rossi), tempo e dimensione allineati, «Salva risposta…» e
  «Copia» a destra, poi le schede a pillola. Il divisore è un filo sottile che diventa d'accento
  sotto il mouse e mentre lo si trascina.
- Errori di rete e risposte d'errore selezionabili, con «Copia errore».
- «Salva risposta…» scrive `<nome>.response.<ext>` accanto alla richiesta.

## Console momentanee

Dal menu Strumenti una console REST, SOAP o SQL che non crea file: buffer in memoria, stessa vista
delle richieste `.http` o del foglio SQL.

- `Ctrl+S` chiede se crearne un file (proposto nella cartella del workspace) o lasciarla
  momentanea; salvata, diventa un file normale.
- Chiudendo una console modificata: salva come file, scarta, annulla.
- Restano aperte finché l'app è aperta, non fra un avvio e l'altro.

## Finestra del prompt

Dal menu Strumenti, dal menu dell'intestazione di un pane agente (con quel pane come
destinazione) e dalla proposta all'incolla lungo. Nessuna scorciatoia.

- Due sezioni affiancate: «Prima» è l'editor del prompt, «Dopo» è in sola lettura e mostra il
  testo che partirà, ricalcolato dopo una breve pausa mentre scrivi; in cima a ciascuna c'è il
  peso in token.
- Le note del controllo compaiono sottolineate nel «Prima» e in elenco con i loro pulsanti; le
  trasformazioni del materiale incollato hanno il pulsante «Annulla», che riporta quel blocco
  all'originale.
- La barra in basso mostra la destinazione: aperta dal menu Strumenti è l'ultimo pane agente con
  il focus nella tab corrente, altrimenti nessuna e «Invia» resta spento finché non la scegli
  dal menu delle destinazioni (agenti della colonna AGENTI con il loro stato). «Invia a …»
  manda il «Dopo» al pane, «Incolla senza inviare» lo incolla senza premer Invio, «Copia» lo
  mette negli appunti.
- Chiusa senza inviare conserva il testo fino alla chiusura dell'app; alla riapertura lo
  ritrovi. Si stacca in una finestra come gli altri documenti dell'editor.
