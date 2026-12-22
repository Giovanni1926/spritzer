# Finestra del prompt

La finestra del prompt analizza il testo da mandare all'agente e riduce il materiale incollato
secondo il tipo di blocco, per risparmiare token senza perdere quello che serve all'agente. Ogni
riduzione è reversibile: annullando la sua voce torna il testo originale byte per byte e le altre
riduzioni restano.

## Riduzioni del materiale incollato

- **Colori del terminale**: le sequenze di escape ANSI (colori, iperlink, titolo) spariscono; il
  risultato è uguale a quello del testo copiato senza colori.
- **Log ripetitivo**: numeri, id, indirizzi IP e percorsi diventano segnaposto (`<N>`, `<ID>`,
  `<IP>`, `<PERCORSO>`), e le righe con lo stesso modello si raggruppano in `[xN] modello` (per
  esempio `[x38] test <NOME> ... ok`). Le righe d'errore, il panic con i valori attesi e trovati,
  il riepilogo `test result:` e i frame di stack restano interi.
- **Stack trace**: dei frame di Rust (anche il backtrace MSVC), .NET, Python e JavaScript restano
  quelli il cui file è nel workspace del progetto, compattati in una riga ciascuno; gli altri
  diventano una riga con il conteggio (`6 frame di std e core omessi`, oppure `N frame omessi`).
  Il messaggio d'errore che precede lo stack resta com'è.
- **JSON**: gli array con più di tre elementi diventano un elemento d'esempio più il numero degli
  altri (`...+199 elementi della stessa forma (su 200)`), anche nei campi annidati; il JSON corto
  resta intero.
- **Griglie di risultati**: tabelle ASCII, Markdown o TSV con più di cinque righe diventano
  intestazione, prime cinque righe e conteggio (`... 100 righe in totale, 95 omesse`).
- **Segreti**: le stringhe ad alta entropia (token, chiavi, hash) diventano `<segreto>`, lasciando
  il resto della riga (per esempio `Authorization: Bearer <segreto>`). Gli UUID restano interi.

Limiti: l'analisi è pura e non modifica i file; il log di esempio `cargo test sql::` scende da
circa 2.100 a circa 380 token.
