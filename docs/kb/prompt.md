# Finestra del prompt

La finestra «Prima» e «Dopo» per comporre un prompt e vedere cosa entra nel contesto.

## File probabili dalla descrizione

Quando il prompt descrive a parole una parte dell'app o del progetto («la voce Stacca in una
finestra non funziona», «il pannello del consumo»), la finestra propone pochi file probabili da
aggiungere al «Dopo».

- Sono proposte: entrano nel «Dopo» solo con un click, mai da sole.
- Ogni proposta dice da dove viene: etichetta trovata nel codice, etichetta tradotta da una
  tabella di traduzione, titolo della documentazione del progetto, oppure un file già toccato da
  un prompt simile dello storico.
- Le etichette fra virgolette o dopo «la voce», «il pulsante», «il menu» (e gli equivalenti
  inglesi) si cercano nel codice così come sono. Con le tabelle di traduzione (`i18n.rs` in
  Spritzer, file JSON di lingua, `.po`, `.resx` altrove) l'etichetta italiana porta anche a
  quella inglese e viceversa, e alla chiave usata dal codice.
- I titoli della documentazione del progetto (in Spritzer `docs/kb/` e
  `docs/ARCHITETTURA.md`) accostati alle parole del prompt portano ai file del codice che li
  nominano.
- In un workspace senza tabelle di traduzione resta solo la ricerca letterale (e la
  documentazione o lo storico se presenti), senza errori.
- Limite: sono suggerimenti per parole, non capiscono il significato; i file proposti vanno
  controllati prima di aggiungerli.
